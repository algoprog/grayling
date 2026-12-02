//! The command line: `grayling-desktop [--settings [PAGE]] [--hidden] [--quit] [--version]`.
//!
//! `--settings` is what the input method's menu and the IBus setup button start; `--hidden` is what autostart adds (no window opens:
//! the tray is enough); `--quit` asks the copy that runs to end (a second start tells the first, see `single-instance`); `--version`
//! prints the version and ends, before anything else starts. `--updates check|install` is the app's own: the process that looks for a
//! newer version and installs it (updates.rs).

/// What a start was asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Args {
    /// `--settings`: the page asked for ("" for the Settings window as it was).
    pub settings: Option<String>,
    pub hidden: bool,
    pub quit: bool,
    pub version: bool,
    pub help: bool,
    /// `--updates`: this is the updater's process, and its job (`check`, `install`).
    pub updates: Option<String>,
}

impl Args {
    /// The Settings window this start asks for: `Some(page)` (empty: as it was). `--hidden` takes the window back when no page is named: the
    /// AppImage's launcher adds `--settings` to whatever it is given, so `Grayling.AppImage --hidden` arrives as `--settings --hidden`.
    pub fn settings_window(&self) -> Option<&str> {
        self.settings.as_deref().filter(|p| !p.is_empty() || !self.hidden)
    }
}

/// The pages of the Settings window (docs/desktop-ui.md).
pub const PAGES: [&str; 6] = ["general", "suggestions", "programs", "learning", "model", "about"];

/// Parses the arguments after the program's name. Unknown ones are ignored (a second start may bring the system's own: a file, a URL).
pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Args {
    let mut a = Args::default();
    let mut it = args.into_iter().peekable();
    while let Some(x) = it.next() {
        match x.as_str() {
            "--settings" => {
                let page = match it.peek() {
                    Some(p) if !p.starts_with('-') => it.next().unwrap_or_default(),
                    _ => String::new(),
                };
                a.settings = Some(if PAGES.contains(&page.as_str()) { page } else { String::new() });
            }
            "--hidden" => a.hidden = true,
            "--quit" => a.quit = true,
            "--version" | "-V" => a.version = true,
            "--help" | "-h" => a.help = true,
            "--updates" => {
                let job = it.next().unwrap_or_default();
                a.updates = Some(if job == "install" || job == "download" { job } else { "check".to_string() });
            }
            _ => {}
        }
    }
    a
}

pub const HELP: &str = "grayling-desktop: Grayling's tray app (suggestions as you type).

  grayling-desktop                 start (or show Settings when it runs already)
  grayling-desktop --settings [PAGE]   open Settings (general, suggestions, programs, learning, model, about)
  grayling-desktop --hidden        start without opening a window (what starting at sign-in does)
  grayling-desktop --quit          end the copy that runs
  grayling-desktop --version
";

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Args {
        parse(a.iter().map(|s| s.to_string()))
    }

    #[test]
    fn the_flags() {
        assert_eq!(p(&[]), Args::default());
        assert_eq!(p(&["--hidden"]), Args { hidden: true, ..Args::default() });
        assert_eq!(p(&["--settings"]).settings.as_deref(), Some(""));
        assert_eq!(p(&["--settings", "learning"]).settings.as_deref(), Some("learning"));
        assert_eq!(p(&["--settings", "nope"]).settings.as_deref(), Some(""));
        // A flag after --settings is not its page.
        let a = p(&["--settings", "--hidden"]);
        assert_eq!(a.settings.as_deref(), Some(""));
        assert!(a.hidden);
        assert!(p(&["--quit"]).quit);
        assert!(p(&["-V"]).version);
        assert!(p(&["/some/file", "--unknown"]).settings.is_none());
        // The AppImage's launcher: `--settings` first, then what was asked.
        assert_eq!(p(&["--settings", "--hidden"]).settings_window(), None);
        assert_eq!(p(&["--settings"]).settings_window(), Some(""));
        assert_eq!(p(&["--settings", "about", "--hidden"]).settings_window(), Some("about"));
        assert_eq!(p(&["--hidden"]).settings_window(), None);
        assert_eq!(p(&["--updates", "install"]).updates.as_deref(), Some("install"));
        assert_eq!(p(&["--updates", "download"]).updates.as_deref(), Some("download"));
        assert_eq!(p(&["--updates", "check"]).updates.as_deref(), Some("check"));
        assert_eq!(p(&["--updates"]).updates.as_deref(), Some("check"));
        assert!(p(&["--hidden"]).updates.is_none());
    }
}
