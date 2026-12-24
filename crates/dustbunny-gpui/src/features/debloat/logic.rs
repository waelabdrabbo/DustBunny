//! What a selection of tweaks means: which rows match, what changes, and how
//! far the system is from optimized.

use dustbunny_core::debloat::{
    BaselineView, ChangeRequest, HistoryKind, HistoryRecord, ItemStatus, PresetView, TweakView,
};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The wanted state of every tweak that is about to change.
pub type Choice = BTreeMap<String, bool>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    All,
    Enabled,
    Optimized,
    Pending,
}

pub fn applied(tweak: &TweakView) -> bool {
    tweak.enabled == Some(tweak.apply_enables)
}

pub fn changeable(tweak: &TweakView) -> bool {
    tweak.available && tweak.enabled.is_some()
}

pub fn matches(tweak: &TweakView, query: &str, category: Option<&str>) -> bool {
    category.is_none_or(|category| tweak.category == category)
        && (query.is_empty()
            || [
                &tweak.name,
                &tweak.summary,
                &tweak.description,
                &tweak.side_effect,
                &tweak.state_label,
            ]
            .iter()
            .any(|text| text.to_lowercase().contains(query)))
}

pub fn has_status(tweak: &TweakView, status: Status, choice: &Choice) -> bool {
    match status {
        Status::All => true,
        Status::Enabled => changeable(tweak) && !applied(tweak),
        Status::Optimized => tweak.available && applied(tweak),
        Status::Pending => choice.contains_key(&tweak.id),
    }
}

pub fn requests(choice: &Choice) -> Vec<ChangeRequest> {
    let request = |(id, enabled): (&String, &bool)| ChangeRequest {
        id: id.clone(),
        enabled: *enabled,
    };
    choice.iter().map(request).collect()
}

/// Flips a tweak; one back in its current state is no longer a change.
pub fn toggle(choice: &mut Choice, tweak: &TweakView) {
    let Some(enabled) = tweak.enabled.filter(|_| tweak.available) else {
        return;
    };
    if choice.remove(&tweak.id).is_none() {
        choice.insert(tweak.id.clone(), !enabled);
    }
}

/// The wanted states that would change something here.
pub fn effective<'a>(
    wanted: impl IntoIterator<Item = (&'a str, bool)>,
    tweaks: &[TweakView],
) -> Choice {
    let known: HashMap<_, _> = tweaks.iter().map(|it| (it.id.as_str(), it)).collect();
    wanted
        .into_iter()
        .filter(|(id, enabled)| {
            known
                .get(id)
                .is_some_and(|tweak| changeable(tweak) && tweak.enabled != Some(*enabled))
        })
        .map(|(id, enabled)| (id.to_owned(), enabled))
        .collect()
}

pub fn preset(preset: &PresetView, tweaks: &[TweakView]) -> Choice {
    let known: HashMap<_, _> = tweaks.iter().map(|it| (it.id.as_str(), it)).collect();
    let wanted = preset.tweak_ids.iter().filter_map(|id| {
        let tweak = known.get(id.as_str())?;
        Some((id.as_str(), tweak.apply_enables))
    });
    effective(wanted, tweaks)
}

/// Tweaks applied now, and once the pending changes ran.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub total: usize,
    pub now: usize,
    pub then: usize,
}

impl Tally {
    pub fn of<'a>(tweaks: impl Iterator<Item = &'a TweakView>, choice: &Choice) -> Self {
        let mut tally = Self::default();
        for tweak in tweaks {
            let now = applied(tweak);
            let then = choice
                .get(&tweak.id)
                .map_or(now, |target| *target == tweak.apply_enables);
            tally.total += 1;
            tally.now += usize::from(now);
            tally.then += usize::from(then);
        }
        tally
    }

    pub fn percent(self, done: usize) -> u64 {
        if self.total == 0 {
            return 0;
        }
        (done as f64 / self.total as f64 * 100.).round() as u64
    }

    /// Shares of the track that stay, are added, and are taken back.
    pub fn shares(self) -> [f32; 3] {
        let share = |count: usize| count as f32 / self.total.max(1) as f32;
        [
            share(self.now.min(self.then)),
            share(self.then.saturating_sub(self.now)),
            share(self.now.saturating_sub(self.then)),
        ]
    }
}

/// The overall figure leaves out what needs consent or carries high risk.
pub fn counts_for_posture(tweak: &TweakView) -> bool {
    tweak.available
        && tweak.risk != dustbunny_core::debloat::Risk::High
        && !tweak.consent_required
        && !tweak.apply_enables
}

/// Splits items by category, in the order each first appears.
pub fn by_category<T>(items: Vec<T>, category: impl Fn(&T) -> String) -> Vec<(String, Vec<T>)> {
    let mut groups: Vec<(String, Vec<T>)> = Vec::new();
    for item in items {
        let name = category(&item);
        match groups.iter_mut().find(|(known, _)| *known == name) {
            Some((_, group)) => group.push(item),
            None => groups.push((name, vec![item])),
        }
    }
    groups
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undo {
    Restorable,
    Restored,
    None,
}

/// What each change of a run can still be: only the newest apply of a tweak
/// whose original state is saved can be restored. `history` is newest first.
pub fn undo_states(
    history: &[HistoryRecord],
    baseline: &[BaselineView],
) -> HashMap<String, Vec<Undo>> {
    let saved: HashSet<_> = baseline.iter().map(|it| it.tweak_id.as_str()).collect();
    let mut newest: HashMap<&str, HistoryKind> = HashMap::new();
    let mut states = HashMap::new();
    for record in history {
        let changes = record.kind == HistoryKind::Apply && !record.dry_run;
        let undo = record.items.iter().map(|item| {
            if !changes || item.status != ItemStatus::Changed {
                return Undo::None;
            }
            match newest.get(item.tweak_id.as_str()) {
                Some(HistoryKind::Restore | HistoryKind::RestoreAll) => Undo::Restored,
                _ if !saved.contains(item.tweak_id.as_str()) => Undo::Restored,
                Some(HistoryKind::Apply) => Undo::None,
                None => Undo::Restorable,
            }
        });
        states.insert(record.id.clone(), undo.collect());
        if !record.dry_run {
            for item in &record.items {
                if item.status == ItemStatus::Changed {
                    newest.entry(&item.tweak_id).or_insert(record.kind);
                }
            }
        }
    }
    states
}

#[cfg(test)]
mod tests {
    use super::*;
    use dustbunny_core::debloat::{
        CapturedState, HistoryItem, RecordStatus, Restart, Risk, TargetPlatform, catalog_for,
    };

    fn tweak(id: &str, enabled: Option<bool>, apply_enables: bool) -> TweakView {
        TweakView {
            id: id.into(),
            category: "privacy".into(),
            name: id.to_uppercase(),
            summary: String::new(),
            description: String::new(),
            benefit: String::new(),
            side_effect: String::new(),
            risk: Risk::Low,
            preset: None,
            consent_required: false,
            requires_admin: false,
            restart: Restart::None,
            available: true,
            unavailable_reason: None,
            enabled,
            partial: false,
            state_label: String::new(),
            can_enable: true,
            can_disable: true,
            enable_blocked_reason: None,
            managed: false,
            apply_enables,
            drifted: false,
            desired_enabled: None,
            targets: Vec::new(),
        }
    }

    #[test]
    fn a_choice_holds_only_real_changes() {
        let on = tweak("on", Some(true), false);
        let mut choice = Choice::new();
        toggle(&mut choice, &on);
        assert_eq!(choice, Choice::from([("on".into(), false)]));
        toggle(&mut choice, &on);
        toggle(&mut choice, &tweak("unread", None, false));
        assert!(choice.is_empty());

        let tweaks = [
            on,
            tweak("off", Some(false), false),
            tweak("cap", Some(false), true),
        ];
        let set = PresetView {
            id: "essential".into(),
            label: String::new(),
            description: String::new(),
            tweak_ids: ["on", "off", "cap", "gone"].map(String::from).into(),
            available_count: 3,
        };
        let expected = Choice::from([("cap".into(), true), ("on".into(), false)]);
        assert_eq!(preset(&set, &tweaks), expected);

        let tally = Tally::of(tweaks.iter(), &expected);
        assert_eq!(
            tally,
            Tally {
                total: 3,
                now: 1,
                then: 3
            }
        );
        assert_eq!(
            (tally.percent(tally.now), tally.percent(tally.then)),
            (33, 100)
        );
        let back = Tally::of(tweaks.iter(), &Choice::from([("off".into(), true)]));
        assert_eq!(back.shares(), [0., 0., 1. / 3.]);
        assert_eq!(Tally::default().percent(0), 0);
    }

    #[test]
    fn status_and_search_narrow_the_list() {
        let (on, off) = (
            tweak("on", Some(true), false),
            tweak("off", Some(false), false),
        );
        let choice = Choice::from([("off".into(), true)]);
        let shown = |status| [&on, &off].map(|it| has_status(it, status, &choice));
        assert_eq!(shown(Status::Enabled), [true, false]);
        assert_eq!(shown(Status::Optimized), [false, true]);
        assert_eq!(shown(Status::Pending), [false, true]);
        assert!(matches(&on, "on", Some("privacy")) && !matches(&on, "on", Some("ads")));
        assert!(!matches(&on, "nothing", None));
    }

    fn record(id: &str, kind: HistoryKind, items: &[(&str, ItemStatus)]) -> HistoryRecord {
        let any = catalog_for(TargetPlatform::MacOs).tweaks.remove(0);
        let state = CapturedState::MacSpotlight {
            index_enabled: true,
        };
        let item = |(id, status): &(&str, ItemStatus)| HistoryItem {
            tweak_id: (*id).into(),
            name: String::new(),
            category: String::new(),
            risk: Risk::Low,
            before_label: String::new(),
            after_label: String::new(),
            status: *status,
            message: String::new(),
            tweak: any.clone(),
            before_state: state.clone(),
            after_state: None,
        };
        HistoryRecord {
            id: id.into(),
            kind,
            started_at: String::new(),
            finished_at: String::new(),
            platform: TargetPlatform::MacOs,
            os_name: String::new(),
            dry_run: false,
            status: RecordStatus::Completed,
            items: items.iter().map(item).collect(),
            warnings: Vec::new(),
            requires_restart: Restart::None,
            requested: items.len(),
        }
    }

    #[test]
    fn only_the_newest_saved_change_can_be_restored() {
        use ItemStatus::Changed;
        let history = [
            record("new", HistoryKind::Restore, &[("b", Changed)]),
            record(
                "mid",
                HistoryKind::Apply,
                &[("a", Changed), ("c", ItemStatus::Failed)],
            ),
            record(
                "old",
                HistoryKind::Apply,
                &[("a", Changed), ("b", Changed), ("gone", Changed)],
            ),
        ];
        let saved = ["a", "b"].map(|id| BaselineView {
            tweak_id: id.into(),
            name: String::new(),
            captured_at: String::new(),
        });
        let states = undo_states(&history, &saved);
        assert_eq!(states["new"], [Undo::None]);
        assert_eq!(states["mid"], [Undo::Restorable, Undo::None]);
        assert_eq!(states["old"], [Undo::None, Undo::Restored, Undo::Restored]);
    }
}
