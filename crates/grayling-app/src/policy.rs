//! Which boxes are left alone (docs/desktop.md, "The seam between the loop and a system"), and which are not kept from.
//!
//! A box is left alone when it is secure, composing or cannot be edited; when it has the class `grayling-box`; when its program is
//! claimed by a client of the host (Hydor), is one the person leaves out, or is on the list that comes with the app: terminals, password
//! managers and password prompts, remote desktops and virtual machines, editors that complete code by themselves, lock and login
//! screens. The person's `let_in` lets a program of that list in again, but never a password manager, a password prompt or a lock screen.
//! **Banking apps cannot be listed** (there are too many, and a web page is a box of a browser): the person leaves them out by name, or
//! a password box (which no browser nor system shows as anything else) is what protects them.
//!
//! Private browser windows are another matter: suggestions still work in them, but nothing typed there goes to the bag
//! ([`Decision::keep`] is false), found by markers in the window's title in the languages of the app.

use crate::settings::Settings;
use crate::system::{App, BoxState};
use grayling_protocol::App as Claimed;

/// What kind of program the list that comes with the app puts one in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Terminal,
    PasswordManager,
    /// A system's password prompt: SecurityAgent, consent.exe, CredentialUIBroker, polkit agents, pinentry.
    PasswordPrompt,
    LockScreen,
    /// A remote desktop or a virtual machine: the keys typed there are another computer's.
    Remote,
    /// An editor that completes code by itself.
    CodeEditor,
}

impl Kind {
    /// Whether the person may let this kind in again.
    pub fn can_be_let_in(self) -> bool {
        matches!(self, Kind::Terminal | Kind::Remote | Kind::CodeEditor)
    }
}

/// Why a box is left alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Secure,
    Composing,
    NotEditable,
    GraylingBox,
    /// A client of the host (Hydor) shows suggestions in that program.
    Claimed,
    /// The person leaves the program out.
    LeftOut,
    /// The list that comes with the app.
    Listed(Kind),
    /// The box holds nothing yet.
    Empty,
}

/// What to do with a box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decision {
    /// `None`: suggestions show in it.
    pub left_alone: Option<Why>,
    /// Whether what is typed in it may go to the bag (never in a password box, a private window, a left-out or claimed program…).
    pub keep: bool,
}

/// A name as it is compared: trimmed, lower case, without a trailing `.exe`.
pub fn norm(s: &str) -> String {
    let s = s.trim().to_lowercase();
    s.strip_suffix(".exe").map(str::to_string).unwrap_or(s)
}

/// The names a program goes by, as they are compared.
fn names_of(app: &App) -> Vec<String> {
    [app.bundle.as_deref(), app.exe.as_deref(), app.wm_class.as_deref()].into_iter().flatten().map(norm).filter(|s| !s.is_empty()).collect()
}

fn matches(pattern: &str, name: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(p) => name.starts_with(p),
        None => pattern == name,
    }
}

/// The list that comes with the app: macOS bundle ids, Windows exe names, Linux `wm_class` and executable names, all lower case, in one
/// list per kind (a trailing `*` matches a prefix).
const LISTED: &[(Kind, &[&str])] = &[
    (
        Kind::Terminal,
        &[
            // macOS
            "com.apple.terminal",
            "com.googlecode.iterm2",
            "com.github.wez.wezterm",
            "net.kovidgoyal.kitty",
            "org.alacritty",
            "io.alacritty",
            "co.zeit.hyper",
            "dev.warp.warp*",
            "com.mitchellh.ghostty",
            "com.raphaelamorim.rio",
            "org.tabby",
            "com.termius-dmg.mac",
            "com.panic.prompt*",
            "com.crowdcafe.windowmanager",
            // Windows
            "windowsterminal",
            "cmd",
            "powershell",
            "powershell_ise",
            "pwsh",
            "conhost",
            "openconsole",
            "wt",
            "wezterm-gui",
            "alacritty",
            "mintty",
            "putty",
            "kitty",
            "conemu",
            "conemu64",
            "hyper",
            "tabby",
            "mobaxterm",
            "wsl",
            "wslhost",
            "bash",
            "git-bash",
            "termius",
            // Linux
            "gnome-terminal",
            "gnome-terminal-server",
            "org.gnome.terminal",
            "org.gnome.console",
            "kgx",
            "ptyxis",
            "org.gnome.ptyxis",
            "konsole",
            "org.kde.konsole",
            "xterm",
            "uxterm",
            "urxvt",
            "rxvt",
            "terminator",
            "tilix",
            "xfce4-terminal",
            "lxterminal",
            "mate-terminal",
            "qterminal",
            "foot",
            "footclient",
            "wezterm",
            "st",
            "st-256color",
            "sakura",
            "guake",
            "yakuake",
            "terminology",
            "cool-retro-term",
            "blackbox",
            "com.raggesilver.blackbox",
            "ghostty",
            "warp",
            "rio",
            "contour",
        ],
    ),
    (
        Kind::PasswordManager,
        &[
            // macOS
            "com.agilebits.onepassword*",
            "com.1password.*",
            "com.bitwarden.desktop",
            "org.keepassxc.keepassxc",
            "com.lastpass.lastpass",
            "com.dashlane.*",
            "com.sinew.enpass-desktop",
            "me.proton.pass*",
            "proton.pass*",
            "com.nordsec.nordpass*",
            "com.callpod.keeper*",
            "com.siber.roboform*",
            "com.apple.passwords",
            "com.apple.keychainaccess",
            "com.apple.keychain-access",
            // Windows
            "1password",
            "bitwarden",
            "keepass",
            "keepassxc",
            "lastpass",
            "dashlane",
            "enpass",
            "protonpass",
            "proton pass",
            "nordpass",
            "keeper",
            "keeperpasswordmanager",
            "roboform",
            "roboform-x64",
            // Linux
            "seahorse",
            "org.gnome.seahorse*",
            "gnome-keyring*",
            "kwalletmanager*",
            "org.kde.kwalletmanager*",
            "kwalletd*",
            "org.kde.kwalletd*",
            "keepass2",
            "proton-pass",
            "protonpass",
            "keepassxc",
            "bitwarden",
            "1password",
            "enpass",
            "nordpass",
            "keeper-password-manager",
            "dashlane",
            "lastpass",
            "roboform",
            "org.gnome.secrets",
            "secrets",
        ],
    ),
    (
        Kind::PasswordPrompt,
        &[
            // macOS
            "com.apple.securityagent",
            "securityagent",
            "com.apple.coreservices.uiagent",
            "com.apple.authd",
            // Windows
            "consent",
            "credentialuibroker",
            "credwiz",
            "sechealthui",
            // Linux: polkit agents, pinentry, askpass
            "polkit-gnome-authentication-agent-1",
            "polkit-kde-authentication-agent-1",
            "polkit-mate-authentication-agent-1",
            "polkit-*",
            "lxqt-policykit-agent",
            "lxqt-policykit*",
            "mate-polkit",
            "xfce-polkit",
            "pkexec",
            "gcr-prompter",
            "gcr-viewer",
            "org.gnome.keyring.prompter*",
            "pinentry*",
            "ssh-askpass*",
            "ksshaskpass",
            "x11-ssh-askpass",
            "lxqt-openssh-askpass",
        ],
    ),
    (
        Kind::LockScreen,
        &[
            // macOS
            "com.apple.loginwindow",
            "loginwindow",
            "com.apple.screensaver.engine",
            // Windows
            "logonui",
            "lockapp",
            "winlogon",
            // Linux
            "gnome-screensaver-dialog",
            "gnome-screensaver*",
            "xscreensaver*",
            "xsecurelock",
            "i3lock*",
            "swaylock*",
            "slock",
            "light-locker",
            "cinnamon-screensaver*",
            "kscreenlocker_greet",
            "org.kde.kscreenlocker_greet",
            "lightdm-gtk-greeter",
            "slick-greeter",
            "unity-greeter",
            "sddm-greeter*",
            "gdm-*",
            "gdm",
            "lxdm*",
            "lockscreen",
            "hyprlock",
            "waylock",
        ],
    ),
    (
        Kind::Remote,
        &[
            // macOS
            "com.microsoft.rdc.macos",
            "com.microsoft.rdc*",
            "com.parallels.*",
            "com.vmware.fusion",
            "com.vmware.*",
            "org.virtualbox.app.*",
            "com.utmapp.utm",
            "com.teamviewer.*",
            "com.anydesk.*",
            "com.apple.screensharing",
            "com.realvnc.*",
            "com.citrix.*",
            "com.rustdesk*",
            "com.philandro.anydesk",
            "com.splashtop.*",
            "com.parsec*",
            "com.nomachine*",
            "org.qemu*",
            "com.getutm*",
            // Windows
            "mstsc",
            "msrdc",
            "msrdcw",
            "teamviewer",
            "anydesk",
            "vncviewer",
            "tvnviewer",
            "virtualbox",
            "virtualboxvm",
            "vmware",
            "vmware-vmx",
            "vmware-view",
            "vmplayer",
            "vmconnect",
            "parsecd",
            "parsec",
            "rustdesk",
            "mremoteng",
            "wfica32",
            "cdviewer",
            "citrixworkspace",
            "splashtop*",
            "anyviewer",
            "remotepc",
            // Linux
            "remmina",
            "org.remmina.remmina",
            "virt-manager",
            "vinagre",
            "virtualbox*",
            "vmware*",
            "qemu*",
            "gnome-boxes",
            "org.gnome.boxes",
            "xfreerdp*",
            "wlfreerdp*",
            "rdesktop",
            "krdc",
            "org.kde.krdc",
            "tigervnc*",
            "x2goclient",
            "xpra",
            "spicy",
            "remote-viewer",
            "looking-glass-client",
            "nxplayer*",
            "moonlight*",
        ],
    ),
    (
        Kind::CodeEditor,
        &[
            // macOS
            "com.microsoft.vscode*",
            "com.visualstudio.code*",
            "com.vscodium*",
            "com.todesktop.230313mzl4w4u92",
            "com.todesktop.*",
            "com.exafunction.windsurf",
            "dev.zed.*",
            "com.sublimetext.*",
            "com.jetbrains.*",
            "com.google.android.studio*",
            "com.apple.dt.xcode",
            "org.vim.macvim",
            "com.panic.nova",
            "com.github.atom",
            "com.lapce*",
            "dev.lapce*",
            "com.neovide*",
            // Windows
            "code",
            "code - insiders",
            "cursor",
            "windsurf",
            "zed",
            "sublime_text",
            "idea",
            "idea64",
            "pycharm",
            "pycharm64",
            "webstorm",
            "webstorm64",
            "clion",
            "clion64",
            "goland",
            "goland64",
            "rider",
            "rider64",
            "phpstorm",
            "phpstorm64",
            "rubymine",
            "rubymine64",
            "datagrip",
            "datagrip64",
            "studio64",
            "devenv",
            "atom",
            "eclipse",
            "gvim",
            "nvim-qt",
            "neovide",
            "lapce",
            // Linux
            "code-oss",
            "codium",
            "vscodium",
            "jetbrains-*",
            "kdevelop",
            "org.kde.kdevelop",
            "gnome-builder",
            "org.gnome.builder",
            "emacs",
            "emacs-gtk*",
            "sublime_text",
            "sublime-text",
            "android-studio",
        ],
    ),
];

/// The kind of a program in the list that comes with the app, if it is in it.
pub fn kind_of(app: &App) -> Option<Kind> {
    let names = names_of(app);
    LISTED.iter().find(|(_, list)| names.iter().any(|n| list.iter().any(|p| matches(p, n)))).map(|(k, _)| *k)
}

// ---- private windows ----

/// Markers in a window's title that say it is a private browser window, as the browsers write them in the languages of the app:
/// English, German, Spanish, French, Portuguese, Greek, Japanese, Chinese (simplified and traditional). Compared after lower-casing and
/// removing accents ([`fold`]), so each is written plainly.
const PRIVATE_MARKERS: &[&str] = &[
    // English (Chrome, Edge, Firefox, Brave, Safari, Opera, Vivaldi, Tor)
    "incognito",
    "inprivate",
    "private browsing",
    "private window",
    "(private)",
    "tor browser",
    // German
    "inkognito",
    "privates fenster",
    "privater modus",
    "privates surfen",
    "privater tab",
    "privates browsen",
    // Spanish
    "ventana privada",
    "navegacion privada",
    "modo privado",
    "ventana de incognito",
    // French
    "navigation privee",
    "fenetre privee",
    "mode prive",
    // Portuguese
    "navegacao privada",
    "janela privada",
    "navegacao anonima",
    "janela anonima",
    "guia anonima",
    "janela anonima",
    "anonima",
    "anonimo",
    "modo privado",
    // Greek (folded: no accents, final sigma as sigma)
    "ανωνυμη περιηγηση",
    "ανωνυμου περιηγησης",
    "ανωνυμο παραθυρο",
    "ιδιωτικη περιηγηση",
    "ιδιωτικο παραθυρο",
    "ιδιωτικης περιηγησης",
    // Japanese
    "プライベートブラウジング",
    "プライベートウィンドウ",
    "プライベート ウィンドウ",
    "シークレット",
    // Chinese: simplified, traditional
    "隐私浏览",
    "隐私窗口",
    "无痕",
    "隐身窗口",
    "隐身模式",
    "隱私瀏覽",
    "隱私視窗",
    "無痕",
    "無痕模式",
    "隱身",
];

/// Lower case, without accents (Latin and Greek), final sigma as sigma: what titles and markers are compared in.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'ç' => 'c',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            'ά' => 'α',
            'έ' => 'ε',
            'ή' => 'η',
            'ί' | 'ϊ' | 'ΐ' => 'ι',
            'ό' => 'ο',
            'ύ' | 'ϋ' | 'ΰ' => 'υ',
            'ώ' => 'ω',
            'ς' => 'σ',
            other => other,
        })
        .collect()
}

/// Whether a window's title says it is a private browser window.
pub fn is_private_title(title: &str) -> bool {
    if title.is_empty() {
        return false;
    }
    let t = fold(title);
    PRIVATE_MARKERS.iter().any(|m| t.contains(&fold(m)))
}

// ---- the policy ----

/// The policy: the list that comes with the app, the person's `left_out` and `let_in`, and the programs claimed by clients of the host.
#[derive(Debug, Clone, Default)]
pub struct Policy {
    left_out: Vec<String>,
    let_in: Vec<String>,
    claims: Vec<Claimed>,
}

impl Policy {
    pub fn new() -> Policy {
        Policy::default()
    }

    /// The person's lists, from the settings.
    pub fn set_lists(&mut self, s: &Settings) {
        self.left_out = s.left_out.iter().map(|x| norm(x)).collect();
        self.let_in = s.let_in.iter().map(|x| norm(x)).collect();
    }

    /// The programs that show suggestions of their own (the host's `claims` event).
    pub fn set_claims(&mut self, apps: Vec<Claimed>) {
        self.claims = apps;
    }

    pub fn claims(&self) -> &[Claimed] {
        &self.claims
    }

    fn claimed(&self, app: &App) -> bool {
        let names = names_of(app);
        let is = |c: &Option<String>, mine: &Option<String>| match (c, mine) {
            (Some(c), Some(m)) => norm(c) == norm(m),
            _ => false,
        };
        self.claims.iter().any(|c| {
            is(&c.bundle, &app.bundle)
                || is(&c.exe, &app.exe)
                || is(&c.wm_class, &app.wm_class)
                // A claim made by the program's file name, where the system gives the other kind of name only.
                || c.exe.as_deref().is_some_and(|e| names.contains(&norm(e)))
        })
    }

    /// What to do with the box.
    pub fn decide(&self, b: &BoxState) -> Decision {
        let alone = |why| Decision { left_alone: Some(why), keep: false };
        if b.secure {
            return alone(Why::Secure);
        }
        if !b.editable {
            return alone(Why::NotEditable);
        }
        if b.composing {
            return alone(Why::Composing);
        }
        if b.classes.iter().any(|c| c == "grayling-box") {
            return alone(Why::GraylingBox);
        }
        if self.claimed(&b.app) {
            return alone(Why::Claimed);
        }
        let names = names_of(&b.app);
        if names.iter().any(|n| self.left_out.contains(n)) {
            return alone(Why::LeftOut);
        }
        if let Some(kind) = kind_of(&b.app)
            && !(kind.can_be_let_in() && names.iter().any(|n| self.let_in.contains(n)))
        {
            return alone(Why::Listed(kind));
        }
        let keep = !is_private_title(&b.title);
        if b.before.is_empty() && b.picked.is_empty() && b.after.is_empty() {
            return Decision { left_alone: Some(Why::Empty), keep };
        }
        Decision { left_alone: None, keep }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn app(bundle: Option<&str>, exe: Option<&str>, wm: Option<&str>) -> App {
        App { pid: 1, bundle: bundle.map(str::to_string), exe: exe.map(str::to_string), name: "x".into(), wm_class: wm.map(str::to_string) }
    }

    fn boxed(a: App) -> BoxState {
        BoxState::new(a, 1, "Hello w", "")
    }

    #[test]
    fn the_list_that_comes_with_the_app() {
        let cases: &[(App, Kind)] = &[
            (app(Some("com.apple.Terminal"), None, None), Kind::Terminal),
            (app(Some("com.googlecode.iterm2"), None, None), Kind::Terminal),
            (app(None, Some("WindowsTerminal"), None), Kind::Terminal),
            (app(None, Some("WindowsTerminal.exe"), None), Kind::Terminal),
            (app(None, Some("gnome-terminal-server"), Some("Gnome-terminal")), Kind::Terminal),
            (app(None, None, Some("konsole")), Kind::Terminal),
            (app(Some("com.1password.1password"), None, None), Kind::PasswordManager),
            (app(Some("com.agilebits.onepassword7"), None, None), Kind::PasswordManager),
            (app(Some("com.bitwarden.desktop"), None, None), Kind::PasswordManager),
            (app(Some("org.keepassxc.keepassxc"), None, None), Kind::PasswordManager),
            (app(Some("com.apple.Passwords"), None, None), Kind::PasswordManager),
            (app(Some("com.apple.keychainaccess"), None, None), Kind::PasswordManager),
            (app(None, Some("1Password"), None), Kind::PasswordManager),
            (app(None, Some("KeePass"), None), Kind::PasswordManager),
            (app(None, Some("KeePassXC"), None), Kind::PasswordManager),
            (app(None, Some("Bitwarden"), None), Kind::PasswordManager),
            (app(None, Some("LastPass"), None), Kind::PasswordManager),
            (app(None, Some("Dashlane"), None), Kind::PasswordManager),
            (app(None, Some("Enpass"), None), Kind::PasswordManager),
            (app(None, Some("NordPass"), None), Kind::PasswordManager),
            (app(None, Some("RoboForm"), None), Kind::PasswordManager),
            (app(None, None, Some("Seahorse")), Kind::PasswordManager),
            (app(None, None, Some("org.gnome.seahorse.Application")), Kind::PasswordManager),
            (app(None, Some("kwalletmanager5"), None), Kind::PasswordManager),
            (app(None, Some("keepassxc"), Some("KeePassXC")), Kind::PasswordManager),
            (app(Some("com.apple.SecurityAgent"), None, None), Kind::PasswordPrompt),
            (app(None, Some("consent"), None), Kind::PasswordPrompt),
            (app(None, Some("consent.exe"), None), Kind::PasswordPrompt),
            (app(None, Some("CredentialUIBroker"), None), Kind::PasswordPrompt),
            (app(None, Some("polkit-gnome-authentication-agent-1"), None), Kind::PasswordPrompt),
            (app(None, Some("pinentry-gtk-2"), None), Kind::PasswordPrompt),
            (app(None, Some("pinentry-gnome3"), None), Kind::PasswordPrompt),
            (app(Some("com.apple.loginwindow"), None, None), Kind::LockScreen),
            (app(None, Some("LogonUI"), None), Kind::LockScreen),
            (app(None, Some("LockApp"), None), Kind::LockScreen),
            (app(None, Some("swaylock"), None), Kind::LockScreen),
            (app(None, Some("i3lock"), None), Kind::LockScreen),
            (app(Some("com.parallels.desktop.console"), None, None), Kind::Remote),
            (app(Some("com.vmware.fusion"), None, None), Kind::Remote),
            (app(Some("com.microsoft.rdc.macos"), None, None), Kind::Remote),
            (app(None, Some("mstsc"), None), Kind::Remote),
            (app(None, Some("VirtualBoxVM"), None), Kind::Remote),
            (app(None, Some("TeamViewer"), None), Kind::Remote),
            (app(None, Some("remmina"), None), Kind::Remote),
            (app(None, Some("qemu-system-x86_64"), None), Kind::Remote),
            (app(Some("com.microsoft.VSCode"), None, None), Kind::CodeEditor),
            (app(Some("com.jetbrains.intellij"), None, None), Kind::CodeEditor),
            (app(Some("dev.zed.Zed"), None, None), Kind::CodeEditor),
            (app(None, Some("Code"), None), Kind::CodeEditor),
            (app(None, Some("idea64"), None), Kind::CodeEditor),
            (app(None, None, Some("jetbrains-idea")), Kind::CodeEditor),
            (app(None, None, Some("Cursor")), Kind::CodeEditor),
        ];
        for (a, kind) in cases {
            assert_eq!(kind_of(a), Some(*kind), "{a:?}");
            let d = Policy::new().decide(&boxed(a.clone()));
            assert_eq!(d.left_alone, Some(Why::Listed(*kind)), "{a:?}");
            assert!(!d.keep);
        }
    }

    #[test]
    fn ordinary_programs_are_not_listed() {
        for a in [
            app(Some("com.apple.TextEdit"), None, None),
            app(Some("com.apple.Safari"), None, None),
            app(Some("com.google.Chrome"), None, None),
            app(None, Some("notepad"), None),
            app(None, Some("msedge"), None),
            app(None, Some("WINWORD"), None),
            app(None, Some("firefox"), Some("firefox")),
            app(None, None, Some("Gedit")),
            app(None, Some("slack"), None),
        ] {
            assert_eq!(kind_of(&a), None, "{a:?}");
            assert_eq!(Policy::new().decide(&boxed(a)).left_alone, None);
        }
    }

    #[test]
    fn let_in_cannot_let_in_what_must_stay_out() {
        let s = Settings::default()
            .merged(&json!({"let_in": ["com.apple.Terminal", "Code", "mstsc", "1Password", "consent", "LogonUI", "com.bitwarden.desktop"]}))
            .unwrap();
        let mut p = Policy::new();
        p.set_lists(&s);
        let d = |a: App| p.decide(&boxed(a)).left_alone;
        assert_eq!(d(app(Some("com.apple.Terminal"), None, None)), None);
        assert_eq!(d(app(None, Some("Code"), None)), None);
        assert_eq!(d(app(None, Some("mstsc"), None)), None);
        assert_eq!(d(app(None, Some("1Password"), None)), Some(Why::Listed(Kind::PasswordManager)));
        assert_eq!(d(app(Some("com.bitwarden.desktop"), None, None)), Some(Why::Listed(Kind::PasswordManager)));
        assert_eq!(d(app(None, Some("consent"), None)), Some(Why::Listed(Kind::PasswordPrompt)));
        assert_eq!(d(app(None, Some("LogonUI"), None)), Some(Why::Listed(Kind::LockScreen)));
    }

    #[test]
    fn left_out_wins_over_let_in() {
        let s = Settings::default().merged(&json!({"left_out": ["notepad", "com.foo.Bar"], "let_in": ["Notepad"]})).unwrap();
        let mut p = Policy::new();
        p.set_lists(&s);
        assert_eq!(p.decide(&boxed(app(None, Some("Notepad.exe"), None))).left_alone, Some(Why::LeftOut));
        assert_eq!(p.decide(&boxed(app(Some("com.foo.bar"), None, None))).left_alone, Some(Why::LeftOut));
        assert_eq!(p.decide(&boxed(app(None, Some("wordpad"), None))).left_alone, None);
    }

    #[test]
    fn claims_and_the_class() {
        let mut p = Policy::new();
        p.set_claims(vec![Claimed { bundle: Some("com.hydor.app".into()), exe: Some("Hydor".into()), wm_class: Some("hydor".into()) }]);
        assert_eq!(p.decide(&boxed(app(Some("com.hydor.app"), None, None))).left_alone, Some(Why::Claimed));
        assert_eq!(p.decide(&boxed(app(None, Some("hydor.exe"), None))).left_alone, Some(Why::Claimed));
        assert_eq!(p.decide(&boxed(app(None, None, Some("Hydor")))).left_alone, Some(Why::Claimed));
        assert_eq!(p.decide(&boxed(app(Some("com.other"), None, None))).left_alone, None);
        let mut b = boxed(app(Some("com.google.Chrome"), None, None));
        b.classes = vec!["x".into(), "grayling-box".into()];
        assert_eq!(p.decide(&b).left_alone, Some(Why::GraylingBox));
    }

    #[test]
    fn the_box_itself() {
        let p = Policy::new();
        let a = app(Some("com.apple.TextEdit"), None, None);
        let mut b = boxed(a.clone());
        b.secure = true;
        assert_eq!(p.decide(&b), Decision { left_alone: Some(Why::Secure), keep: false });
        let mut b = boxed(a.clone());
        b.composing = true;
        assert_eq!(p.decide(&b).left_alone, Some(Why::Composing));
        let mut b = boxed(a.clone());
        b.editable = false;
        assert_eq!(p.decide(&b).left_alone, Some(Why::NotEditable));
        let b = BoxState::new(a.clone(), 1, "", "");
        assert_eq!(p.decide(&b), Decision { left_alone: Some(Why::Empty), keep: true });
        let b = BoxState::new(a, 1, "", "x");
        assert_eq!(p.decide(&b), Decision { left_alone: None, keep: true });
    }

    #[test]
    fn private_windows_suggest_but_keep_nothing() {
        for t in [
            "New Tab - Google Chrome (Incognito)",
            "Neuer Tab – Inkognito",
            "Nueva pestaña - Incógnito",
            "Nouvel onglet — Navigation privée",
            "Nova guia - Janela anônima",
            "Νέα καρτέλα - Ανώνυμη περιήγηση",
            "Νέα καρτέλα — Ιδιωτική περιήγηση — Mozilla Firefox",
            "新しいタブ - シークレット ウィンドウ",
            "新标签页 - 无痕模式",
            "新分頁 - 無痕式",
            "Mozilla Firefox Private Browsing",
            "Start Page — Private Window",
            "Microsoft Edge InPrivate",
            "Privates Fenster",
            "Ventana privada",
            "Nova janela privada",
            "プライベートブラウジング",
            "隐私浏览",
        ] {
            assert!(is_private_title(t), "{t}");
            let mut b = boxed(app(Some("com.google.Chrome"), None, None));
            b.title = t.into();
            assert_eq!(Policy::new().decide(&b), Decision { left_alone: None, keep: false }, "{t}");
        }
        for t in ["", "Inbox - Mail", "Private Eye — a magazine", "Docs – Report", "Ελληνικά – Έγγραφο"] {
            assert!(!is_private_title(t), "{t}");
        }
    }
}
