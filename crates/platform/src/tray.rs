//! The notification area icon of the resident Arke (Windows: `windows/tray.rs`): what it can
//! ask of Arke.

/// What the icon or its menu asks for; queued for the UI thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    /// Restore the last window, creating one only if necessary.
    Open,
    /// Create a separate window even in single-window mode.
    #[cfg(windows)]
    NewWindow,
    /// Open Settings in the last window, creating a window if needed.
    #[cfg(windows)]
    Settings,
    /// Switch "Open folders in Arke" (the setting) on or off
    ToggleTakeover,
    /// Quit Arke
    Quit,
    /// Show the update that was found (its notes and Download)
    Update,
}
