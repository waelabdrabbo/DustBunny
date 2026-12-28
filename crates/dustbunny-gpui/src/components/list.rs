use gpui::{App, FocusHandle, Keystroke, Window};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Rows a page key moves through.
const PAGE: usize = 10;
/// After this pause a new letter starts another prefix.
const TYPE_AHEAD_RESET: Duration = Duration::from_millis(700);

/// Keyboard movement through a list: arrows, Home, End, the page keys and
/// type-ahead. One row at a time is in the tab order.
#[derive(Default)]
pub struct ListNav {
    rows: HashMap<usize, FocusHandle>,
    active: usize,
    typed: Option<(String, Instant)>,
}

impl ListNav {
    /// The focus of a row, kept while the list exists.
    pub fn row(&mut self, index: usize, cx: &App) -> FocusHandle {
        let handle = self
            .rows
            .entry(index)
            .or_insert_with(|| cx.focus_handle())
            .clone();
        handle.tab_stop(index == self.active)
    }

    pub fn active(&self) -> usize {
        self.active
    }

    pub fn focused(&self, window: &Window) -> Option<usize> {
        let mut rows = self.rows.iter();
        rows.find(|(_, focus)| focus.is_focused(window))
            .map(|(index, _)| *index)
    }

    pub fn focus(&mut self, index: usize, window: &mut Window, cx: &mut App) {
        self.active = index;
        let row = self.row(index, cx);
        window.focus(&row, cx);
    }

    /// The row a key moves to, if it moves.
    pub fn target(
        &mut self,
        key: &Keystroke,
        current: usize,
        total: usize,
        name: impl Fn(usize) -> String,
    ) -> Option<usize> {
        if total == 0 {
            return None;
        }
        let modifiers = key.modifiers;
        let jump = if cfg!(target_os = "macos") {
            modifiers.platform
        } else {
            modifiers.control
        };
        let last = total - 1;
        let next = match key.key.as_str() {
            "down" if jump => last,
            "down" => current + 1,
            "up" if jump => 0,
            "up" => current.saturating_sub(1),
            "home" => 0,
            "end" => last,
            "pagedown" => current + PAGE,
            "pageup" => current.saturating_sub(PAGE),
            _ if jump || modifiers.alt || modifiers.control || modifiers.platform => return None,
            _ => return self.type_ahead(key, current, total, name),
        };
        Some(next.min(last))
    }

    fn type_ahead(
        &mut self,
        key: &Keystroke,
        current: usize,
        total: usize,
        name: impl Fn(usize) -> String,
    ) -> Option<usize> {
        let typed = key.key_char.as_deref()?;
        if typed.trim().is_empty() || typed.chars().any(char::is_control) {
            return None;
        }
        let now = Instant::now();
        let mut prefix = match self.typed.take() {
            Some((prefix, at)) if now - at <= TYPE_AHEAD_RESET => prefix,
            _ => String::new(),
        };
        prefix.push_str(&typed.to_lowercase());
        // One letter steps on from this row; more keep a row that still fits.
        let start = current + usize::from(prefix.chars().count() == 1);
        let found = (0..total).map(|step| (start + step) % total).find(|index| {
            let name = name(*index).to_lowercase();
            crate::i18n::unmarked(&name).starts_with(&prefix)
        });
        self.typed = Some((prefix, now));
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_move_by_row_page_edge_and_name() {
        let names = ["Apps", "Books", "Docs", "Downloads", "Music"];
        let mut nav = ListNav::default();
        let mut go = |key: &'static str, from: usize| {
            let mut stroke = Keystroke::parse(key).unwrap();
            if stroke.key.len() == 1 {
                stroke.key_char = Some(stroke.key.clone());
            }
            nav.target(&stroke, from, names.len(), |index| names[index].into())
        };
        assert_eq!(go("down", 1), Some(2));
        assert_eq!(go("down", 4), Some(4));
        assert_eq!(go("up", 0), Some(0));
        assert_eq!(go("pagedown", 1), Some(4));
        assert_eq!(go("home", 3), Some(0));
        assert_eq!(go("end", 0), Some(4));
        let jump = if cfg!(target_os = "macos") {
            "cmd-down"
        } else {
            "ctrl-down"
        };
        assert_eq!(go(jump, 0), Some(4));
        assert_eq!(go("d", 0), Some(2));
        assert_eq!(go("o", 2), Some(2));
        assert_eq!(go("w", 2), Some(3));
        assert_eq!(go("enter", 2), None);
        assert_eq!(go("x", 2), None);
    }
}
