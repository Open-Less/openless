use openless_dictation_contract::DisplayTarget;

type Rect = [f64; 4];

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Screen {
    id: u32,
    cursor: bool,
    bounds: Rect,
}

unsafe extern "C" {
    fn ol_screens(out: *mut Screen, capacity: usize, cursor: bool) -> usize;
    fn ol_frontmost_pid() -> i32;
    fn ol_foreground_bounds(pid: i32, out: *mut f64) -> bool;
}

/// Snapshot the AppKit display order on the UI thread. Quartz geometry queries
/// can then run on a worker without touching AppKit.
pub struct Displays {
    screens: Vec<Screen>,
    target: DisplayTarget,
    pid: i32,
}

impl Displays {
    pub fn current(target: DisplayTarget) -> Self {
        let count = unsafe { ol_screens(std::ptr::null_mut(), 0, false) };
        let mut screens = vec![Screen::default(); count];
        let cursor = target == DisplayTarget::CursorScreen;
        let written = unsafe { ol_screens(screens.as_mut_ptr(), count, cursor) };
        screens.truncate(written);
        let pid = if target == DisplayTarget::ForegroundWindowScreen && screens.len() > 1 {
            unsafe { ol_frontmost_pid() }
        } else {
            0
        };
        Self {
            screens,
            target,
            pid,
        }
    }

    pub fn needs_window_query(&self) -> bool {
        self.pid > 0
    }

    pub fn resolve(&self) -> Vec<u32> {
        let mut bounds = [0.; 4];
        let found = self.needs_window_query()
            && unsafe { ol_foreground_bounds(self.pid, bounds.as_mut_ptr()) };
        select(&self.screens, self.target, found.then_some(bounds))
    }
}

fn select(screens: &[Screen], target: DisplayTarget, foreground: Option<Rect>) -> Vec<u32> {
    let selected = match target {
        DisplayTarget::MainScreen => screens.first(),
        DisplayTarget::CursorScreen => screens.iter().find(|s| s.cursor),
        DisplayTarget::AllScreens => return screens.iter().map(|s| s.id).collect(),
        DisplayTarget::ForegroundWindowScreen => foreground.and_then(|[x1, y1, x2, y2]| {
            let mut largest = 0.;
            let mut chosen = None;
            for screen in screens {
                let [left, top, right, bottom] = screen.bounds;
                let area =
                    (x2.min(right) - x1.max(left)).max(0.) * (y2.min(bottom) - y1.max(top)).max(0.);
                if area > largest {
                    largest = area;
                    chosen = Some(screen);
                }
            }
            chosen
        }),
    };
    selected
        .or_else(|| screens.first())
        .map(|s| s.id)
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use DisplayTarget::*;

    #[test]
    fn cursor_main_and_straddling_foreground_select_physical_displays() {
        let screens = [
            Screen {
                id: 5,
                cursor: false,
                bounds: [0., 0., 1440., 900.],
            },
            Screen {
                id: 9,
                cursor: true,
                bounds: [-1920., -100., 0., 980.],
            },
            Screen {
                id: 8,
                cursor: false,
                bounds: [0., -1080., 1920., 0.],
            },
        ];
        assert_eq!(select(&screens, MainScreen, None), [5]);
        assert_eq!(select(&screens, CursorScreen, None), [9]);
        assert_eq!(select(&screens, AllScreens, None), [5, 9, 8]);
        assert_eq!(
            select(
                &screens,
                ForegroundWindowScreen,
                Some([25., -700., 720., 100.])
            ),
            [8]
        );
        assert_eq!(select(&screens, ForegroundWindowScreen, None), [5]);
        assert_eq!(select(&screens[..1], CursorScreen, None), [5]);
    }
}
