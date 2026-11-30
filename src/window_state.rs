use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Where the window was. Position and size are those of the plain window, even
/// while it is maximized or fullscreen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub position: Option<[f32; 2]>,
    pub size: [f32; 2],
    pub maximized: bool,
    pub fullscreen: bool,
}
impl Default for WindowState {
    fn default() -> Self {
        Self {
            position: None,
            size: [1440.0, 900.0],
            maximized: false,
            fullscreen: false,
        }
    }
}
/// Left, top, width and height, in points.
pub type Rectangle = [f32; 4];
pub const MIN_SIZE: [f32; 2] = [900.0, 550.0];

impl WindowState {
    fn path(dir: &Path) -> PathBuf {
        dir.join("window.json")
    }
    /// The last state, made to fit the screens that are there now.
    pub fn load(dir: &Path, screens: &[Rectangle]) -> Self {
        let mut state = std::fs::read(Self::path(dir))
            .ok()
            .and_then(|b| serde_json::from_slice::<Self>(&b).ok())
            .filter(|s| {
                s.size
                    .iter()
                    .chain(s.position.iter().flatten())
                    .all(|x| x.is_finite())
            })
            .unwrap_or_default();
        let [w, h] = state.size;
        // Enough of the window bar must be on a screen to drag the window by.
        let visible = |[x, y]: [f32; 2]| {
            screens.iter().any(|s| {
                let across = (x + w).min(s[0] + s[2]) - x.max(s[0]);
                across >= 100.0 && y >= s[1] - 1.0 && y + 32.0 <= s[1] + s[3]
            })
        };
        if !screens.is_empty() && state.position.is_some_and(|p| !visible(p)) {
            state.position = None;
        }
        // Without a position the window opens on the main screen.
        if let (None, Some(main)) = (state.position, screens.first()) {
            state.size = [w.min(main[2] * 0.95), h.min(main[3] * 0.9)];
        }
        for (size, min) in state.size.iter_mut().zip(MIN_SIZE) {
            *size = size.max(min);
        }
        state
    }
    pub fn observe(&mut self, window: Rectangle, maximized: bool, fullscreen: bool) {
        self.maximized = maximized;
        self.fullscreen = fullscreen;
        if !maximized && !fullscreen && window[2] >= 100.0 && window[3] >= 100.0 {
            self.position = Some([window[0], window[1]]);
            self.size = [window[2], window[3]];
        }
    }
    pub fn save(&self, dir: &Path) {
        if let Ok(bytes) = serde_json::to_vec(self) {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(Self::path(dir), bytes);
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn screens() -> Vec<Rectangle> {
    vec![]
}
/// The screens, main one first, measured from the main screen's top left.
#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
pub fn screens() -> Vec<Rectangle> {
    use cocoa::{base::id, foundation::NSRect};
    use objc::{class, msg_send, sel, sel_impl};
    unsafe {
        let list: id = msg_send![class!(NSScreen), screens];
        let count: usize = msg_send![list, count];
        let frames: Vec<NSRect> = (0..count)
            .map(|i| {
                let screen: id = msg_send![list, objectAtIndex: i];
                msg_send![screen, frame]
            })
            .collect();
        let Some(height) = frames.first().map(|f| f.size.height) else {
            return vec![];
        };
        frames
            .iter()
            .map(|f| {
                [
                    f.origin.x as f32,
                    (height - f.origin.y - f.size.height) as f32,
                    f.size.width as f32,
                    f.size.height as f32,
                ]
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MAIN: Rectangle = [0.0, 0.0, 1728.0, 1117.0];
    const LEFT: Rectangle = [-1920.0, 0.0, 1920.0, 1080.0];

    #[test]
    fn the_first_launch_is_a_plain_window_that_fits() {
        let dir = std::env::temp_dir().join("databend-no-such-folder");
        let s = WindowState::load(&dir, &[MAIN]);
        assert_eq!(s, WindowState::default());
        assert!(!s.fullscreen && !s.maximized);
        let small = WindowState::load(&dir, &[[0.0, 0.0, 1280.0, 800.0]]);
        assert!(small.size[0] <= 1280.0 && small.size[1] <= 800.0);
    }
    #[test]
    fn later_launches_restore_the_last_state() {
        let dir = std::env::temp_dir().join(format!("databend-window-{}", std::process::id()));
        let mut s = WindowState::default();
        s.observe([-1500.0, 40.0, 1000.0, 700.0], false, false);
        // Going fullscreen keeps the plain size to come back to.
        s.observe([0.0, 0.0, 1728.0, 1117.0], false, true);
        s.save(&dir);
        let back = WindowState::load(&dir, &[MAIN, LEFT]);
        assert_eq!(back, s);
        assert!(back.fullscreen);
        assert_eq!(back.position, Some([-1500.0, 40.0]));
        assert_eq!(back.size, [1000.0, 700.0]);
        // That screen is gone: open on the main one.
        assert_eq!(WindowState::load(&dir, &[MAIN]).position, None);
        std::fs::write(dir.join("window.json"), b"{\"size\":").unwrap();
        assert_eq!(WindowState::load(&dir, &[MAIN]), WindowState::default());
        let _ = std::fs::remove_dir_all(dir);
    }
}
