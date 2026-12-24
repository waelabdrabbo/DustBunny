use crate::charts::lenses::Lens;
use crate::router::Route;
use gpui::{App, Bounds, Global, Pixels, WindowBounds, bounds, point, px, size};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

const UI_FILE: &str = "ui-state.json";
const GEOMETRY_FILE: &str = "window-state.json";
const GEOMETRY_VERSION: u32 = 2;

pub const WINDOW_SIZE: (f32, f32) = (1440., 900.);
pub const WINDOW_MIN_SIZE: (f32, f32) = (1140., 700.);

// shortcut: a separate folder keeps this build away from the shipping app's data, use the default folder at cutover
pub fn data_dir() -> PathBuf {
    let default = dustbunny_core::default_data_dir();
    if std::env::var_os("DUSTBUNNY_DATA_DIR").is_some() {
        default
    } else {
        default.join("gpui-preview")
    }
}

fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn write(path: &Path, value: &impl Serialize) {
    let tmp = path.with_extension("tmp");
    let saved = serde_json::to_vec_pretty(value)
        .map_err(std::io::Error::from)
        .and_then(|bytes| std::fs::write(&tmp, bytes))
        .and_then(|()| std::fs::rename(&tmp, path));
    if let Err(err) = saved {
        tracing::warn!(?err, path = %path.display(), "cannot persist window state");
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiState {
    pub rail_collapsed: bool,
    pub inspector_width: Option<f32>,
    pub last_route: Route,
    /// When the Full Disk Access notice was put away, in epoch seconds.
    pub access_hidden_at: Option<u64>,
    /// A newer version the last check found.
    pub update_version: Option<String>,
    /// When the app last looked for one at launch, in epoch seconds.
    pub update_checked_at: Option<u64>,
    /// The last searches made, newest first.
    pub recent_searches: Vec<RecentSearch>,
    /// The colour lens the charts were last left on.
    pub lens: Lens,
    /// The chart hint is shown until the first drill.
    pub chart_hint_seen: bool,
    /// The order of the list beside the chart.
    pub child_sort: SortField,
    /// The order of the table and columns.
    pub list_sort: Sort,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortField {
    #[default]
    Size,
    Name,
    Items,
    Mtime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sort {
    pub field: SortField,
    pub desc: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self::by(SortField::Size)
    }
}

impl Sort {
    /// A field in the order it is first asked for: names from A, the rest from
    /// the largest.
    pub fn by(field: SortField) -> Self {
        Self {
            field,
            desc: field != SortField::Name,
        }
    }

    pub fn toggled(self, field: SortField) -> Self {
        if self.field == field {
            Self {
                desc: !self.desc,
                ..self
            }
        } else {
            Self::by(field)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchSource {
    Scan,
    Index,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecentSearch {
    pub query: String,
    pub source: SearchSource,
}

struct SavedUi {
    dir: PathBuf,
    state: UiState,
}

impl Global for SavedUi {}

impl UiState {
    pub fn remember_search(&mut self, search: RecentSearch) {
        if search.query.chars().count() < 2 {
            return;
        }
        let lower = search.query.to_lowercase();
        self.recent_searches
            .retain(|other| other.query.to_lowercase() != lower);
        self.recent_searches.insert(0, search);
        self.recent_searches.truncate(5);
    }

    pub fn install(dir: &Path, cx: &mut App) {
        cx.set_global(SavedUi {
            dir: dir.to_owned(),
            state: Self::load(dir),
        });
    }

    pub fn read(cx: &App) -> &Self {
        &cx.global::<SavedUi>().state
    }

    pub fn change(cx: &mut App, change: impl FnOnce(&mut Self)) {
        let saved = cx.global_mut::<SavedUi>();
        let before = saved.state.clone();
        change(&mut saved.state);
        if saved.state != before {
            saved.state.save(&saved.dir);
        }
    }

    pub fn load(dir: &Path) -> Self {
        read(&dir.join(UI_FILE)).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) {
        write(&dir.join(UI_FILE), self);
    }
}

/// Logical pixels, relative to the display named by `display`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Geometry {
    pub version: u32,
    pub display: Option<String>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

impl Geometry {
    pub fn new(bounds: Bounds<Pixels>, display: Option<String>, maximized: bool) -> Self {
        Self {
            version: GEOMETRY_VERSION,
            display,
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            maximized,
        }
    }

    pub fn load(dir: &Path) -> Option<Self> {
        read::<Self>(&dir.join(GEOMETRY_FILE)).filter(|geometry| {
            geometry.version == GEOMETRY_VERSION
                && geometry.width >= 640.
                && geometry.height >= 400.
        })
    }

    pub fn save(&self, dir: &Path) {
        write(&dir.join(GEOMETRY_FILE), self);
    }

    fn bounds(&self) -> Bounds<Pixels> {
        bounds(
            point(px(self.x), px(self.y)),
            size(
                px(self.width.max(WINDOW_MIN_SIZE.0)),
                px(self.height.max(WINDOW_MIN_SIZE.1)),
            ),
        )
    }

    fn reachable_on(&self, display: Bounds<Pixels>) -> bool {
        let overlap = self.bounds().intersect(&display).size;
        overlap.width >= px(100.) && overlap.height >= px(80.)
    }
}

pub fn restore_window(
    geometry: Option<&Geometry>,
    cx: &App,
) -> (Option<gpui::DisplayId>, WindowBounds) {
    let Some(geometry) = geometry else {
        let size = size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1));
        return (None, WindowBounds::centered(None, size, cx));
    };
    let display = cx.displays().into_iter().find(|display| {
        display.uuid().ok().map(|id| id.to_string()) == geometry.display
            && geometry.reachable_on(display.bounds())
    });
    let bounds = match &display {
        Some(_) => geometry.bounds(),
        None => Bounds::centered(None, geometry.bounds().size, cx),
    };
    let restored = if geometry.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    (display.map(|display| display.id()), restored)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_search_moves_to_the_top_and_only_five_are_kept() {
        let search = |query: &str| RecentSearch {
            query: query.to_owned(),
            source: SearchSource::Index,
        };
        let mut state = UiState::default();
        for query in ["one", "two", "three", "four", "five", "six", "TWO", "x"] {
            state.remember_search(search(query));
        }
        let kept: Vec<_> = state.recent_searches.iter().map(|it| &it.query).collect();
        assert_eq!(kept, ["TWO", "six", "five", "four", "three"]);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("dustbunny-gpui-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn geometry(x: f32, y: f32) -> Geometry {
        let frame = bounds(point(px(x), px(y)), size(px(1200.), px(800.)));
        Geometry::new(frame, None, false)
    }

    #[test]
    fn state_round_trips_and_survives_a_broken_file() {
        let dir = temp_dir("state");
        assert_eq!(UiState::load(&dir), UiState::default());
        let state = UiState {
            rail_collapsed: true,
            inspector_width: Some(320.),
            last_route: Route::Apps,
            ..UiState::default()
        };
        state.save(&dir);
        assert_eq!(UiState::load(&dir), state);
        std::fs::write(dir.join(UI_FILE), "{").unwrap();
        assert_eq!(UiState::load(&dir), UiState::default());

        let saved = geometry(40., 60.);
        saved.save(&dir);
        assert_eq!(Geometry::load(&dir), Some(saved.clone()));
        Geometry {
            version: 1,
            ..saved
        }
        .save(&dir);
        assert_eq!(Geometry::load(&dir), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_window_left_off_screen_is_not_reachable() {
        let display = bounds(point(px(0.), px(0.)), size(px(1512.), px(982.)));
        assert!(geometry(40., 60.).reachable_on(display));
        assert!(!geometry(1450., 60.).reachable_on(display));
        assert!(!geometry(40., -760.).reachable_on(display));
    }
}
