//! Which boxes are left alone (docs/desktop.md, "The seam between the loop and a system"), and which are not kept from.
//!
//! A box is left alone when it is secure, composing or cannot be edited; when it has the class `grayling-box` or says that it completes
//! inline by itself (`BoxState::own_suggestions`: suggestions never show twice in a box); when it cannot be seen (a web editor types
//! into a hidden box somewhere else: [`is_hidden`]); when its program is
//! claimed by a client of the host (Hydor), is one the person leaves out, or is on the list that comes with the app: terminals, password
//! managers and password prompts, remote desktops and virtual machines, editors that complete code by themselves, programs with
//! predictions of their own (Edge, Word, Outlook), spreadsheets (Tab moves to the next cell there), lock and login screens. Web pages
//! that are such programs (Google Docs, Sheets, Slides, Excel on the web) are found by the window's title ([`title_kind`]).
//! The person's `let_in` lets a program of that list in again, but never a password manager, a password prompt or a lock screen.
//! **Banking apps cannot be listed** (there are too many, and a web page is a box of a browser): the person leaves them out by name, or
//! a password box (which no browser nor system shows as anything else) is what protects them.
//!
//! Private browser windows are another matter: suggestions still work in them, but nothing typed there goes to the bag
//! ([`Decision::keep`] is false), found by markers in the window's title in the languages of the app.

use crate::settings::Settings;
use crate::system::{App, BoxState, Rect};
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
    /// A program with grey predictions of its own (Edge, Word, Outlook, Google Docs): they would show beside ours.
    OwnSuggestions,
    /// A spreadsheet: Tab moves to the next cell there, and cells have completions of their own.
    Spreadsheet,
}

impl Kind {
    /// Whether the person may let this kind in again.
    pub fn can_be_let_in(self) -> bool {
        matches!(self, Kind::Terminal | Kind::Remote | Kind::CodeEditor | Kind::OwnSuggestions | Kind::Spreadsheet)
    }
}

/// Why a box is left alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Secure,
    Composing,
    NotEditable,
    GraylingBox,
    /// The box says that it completes inline by itself (ARIA `autocomplete` `inline` or `both`).
    OwnSuggestions,
    /// A box that cannot be seen: smaller than [`MIN_BOX`], or outside every screen.
    Hidden,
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
    (
        Kind::OwnSuggestions,
        &[
            // Microsoft Edge: text prediction. Word and Outlook: predictive text.
            // macOS
            "com.microsoft.edgemac*",
            "com.microsoft.word",
            "com.microsoft.outlook",
            // Windows
            "msedge",
            "winword",
            "outlook",
            "olk",
            // Linux
            "microsoft-edge*",
        ],
    ),
    (
        Kind::Spreadsheet,
        &[
            // macOS
            "com.microsoft.excel",
            "com.apple.numbers",
            "com.apple.iwork.numbers",
            // Windows
            "excel",
            // Linux (LibreOffice Calc is `libreoffice-calc` as a window class)
            "gnumeric",
            "libreoffice-calc",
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

// ---- web pages that are such programs ----

/// Web apps found by the window's title: the app's name as the page's title ends with it (`Untitled document - Google Docs`), in the
/// languages of the app as the browser shows them (the names are Google's own, as its help pages write them), folded and without
/// spaces (see [`title_kind`]).
const TITLES: &[(Kind, &[&str])] = &[
    (
        Kind::OwnSuggestions,
        &[
            // Google Docs: English, German and French keep the English name
            "Google Docs",
            "Documentos de Google",
            "Documentos Google",
            "Έγγραφα Google",
            "Google ドキュメント",
            "Google 文档",
            "Google 文件",
            // Google Slides
            "Google Slides",
            "Google Präsentationen",
            "Presentaciones de Google",
            "Apresentações Google",
            "Παρουσιάσεις Google",
            "Google スライド",
            "Google 幻灯片",
            "Google 簡報",
        ],
    ),
    (
        Kind::Spreadsheet,
        &[
            // Google Sheets
            "Google Sheets",
            "Google Tabellen",
            "Hojas de cálculo de Google",
            "Planilhas Google",
            "Folhas de cálculo Google",
            "Υπολογιστικά φύλλα Google",
            "Google スプレッドシート",
            "Google 表格",
            "Google 試算表",
            // Excel on the web, LibreOffice Calc
            "Excel",
            "Excel Online",
            "Microsoft Excel Online",
            "Excel for the web",
            "LibreOffice Calc",
        ],
    ),
];

/// Words that say a title's segment is the browser's own (`Google Chrome`, `Mozilla Firefox`, `Microsoft Edge`…).
const BROWSER_WORDS: &[&str] = &[
    "chrome",
    "chromium",
    "firefox",
    "edge",
    "safari",
    "brave",
    "opera",
    "vivaldi",
    "arc",
    "zen",
    "orion",
    "librewolf",
    "waterfox",
    "tor",
    "duckduckgo",
    "falkon",
    "epiphany",
    "konqueror",
    "yandex",
    "samsung",
    "whale",
];

/// A title cut at its separators (` - `, ` – `, ` — `, ` | `, ` · `, ` • `), each part folded and without spaces.
fn segments(title: &str) -> Vec<String> {
    let t = title.replace('\u{a0}', " ");
    let mut out = vec![String::new()];
    let chars: Vec<char> = t.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let sep =
            chars[i] == ' ' && i + 2 < chars.len() && matches!(chars[i + 1], '-' | '–' | '—' | '|' | '·' | '•') && chars[i + 2] == ' ';
        if sep {
            out.push(String::new());
            i += 3;
        } else {
            out.last_mut().unwrap().push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Whether a title's segment is the browser's: one of its words is a browser's name.
fn is_browser_segment(seg: &str) -> bool {
    fold(seg).split(|c: char| !c.is_alphanumeric()).any(|w| BROWSER_WORDS.contains(&w))
}

/// Whether a window's title says it is a web app of one of `names`: the name is a part of the title between separators, and the last one
/// before the browser's own name (`Budget - Google Sheets - Google Chrome`) or at its end. A page that only mentions a name (`How to use
/// Google Docs - Wikipedia - Firefox`) is not. Looked at as private windows are: compared, never kept.
pub fn title_names_app(title: &str, names: &[&str]) -> bool {
    title_app_index(title, |p| names.iter().any(|n| squash(n) == p)).is_some()
}

fn squash(s: &str) -> String {
    fold(s).split_whitespace().collect::<String>()
}

/// The index of the first of `title`'s segments that `is_app` accepts (given squashed) and that stands where an app's name does.
fn title_app_index(title: &str, is_app: impl Fn(&str) -> bool) -> Option<usize> {
    if title.is_empty() {
        return None;
    }
    let parts = segments(title);
    for (i, p) in parts.iter().enumerate() {
        let p = squash(p);
        if p.is_empty() {
            continue;
        }
        let rest_is_browser = parts.get(i + 1).is_none_or(|n| is_browser_segment(n));
        if rest_is_browser && is_app(&p) {
            return Some(i);
        }
    }
    None
}

/// The kind of web app a window's title says it is, if any (see [`title_names_app`]).
pub fn title_kind(title: &str) -> Option<Kind> {
    TITLES.iter().find(|(_, names)| title_names_app(title, names)).map(|(kind, _)| *kind)
}

// ---- pages that have Grayling in them, in browsers that do not say so ----

/// Firefox and what is made of it: it tells accessibility clients neither a box's classes (macOS and Windows) nor, on macOS, its
/// `aria-autocomplete`, so a box of `grayling/web` cannot be told from another one there.
const FIREFOX: &[&str] =
    &["org.mozilla.*", "firefox*", "librewolf*", "waterfox*", "net.waterfox.*", "zen", "zen-*", "app.zen-browser.*", "floorp*"];

/// Web apps with Grayling in them, by the name their pages' titles end with.
const EMBEDDING: &[&str] = &["Hydor"];

/// Whether a title is one of a web app with Grayling in it: `Hydor`, `(3) Hydor`, `Notes · Hydor`, with or without the browser's own name
/// after it. A page that only mentions one is not.
fn is_embedding_title(title: &str) -> bool {
    let parts = segments(title);
    let n = match parts.last() {
        Some(last) if parts.len() > 1 && is_browser_segment(last) => parts.len() - 1,
        _ => parts.len(),
    };
    let Some(name) = parts[..n].last() else { return false };
    let name = name.trim();
    // A count of what waits, in front: `(3) Hydor`.
    let name = match name.strip_prefix('(').and_then(|r| r.split_once(')')) {
        Some((count, rest)) if !count.is_empty() && count.chars().all(|c| c.is_ascii_digit()) => rest.trim(),
        _ => name,
    };
    EMBEDDING.iter().any(|e| fold(e) == fold(name))
}

// ---- boxes that cannot be seen ----

/// The smallest box a person can see and type in: smaller than this wide or this high, a box is a hidden one (a web editor such as Google
/// Docs types into a 1 × 1 box somewhere else).
pub const MIN_BOX: (f64, f64) = (40.0, 10.0);

/// Whether a box cannot be seen: it has bounds and they are smaller than [`MIN_BOX`], or (when the system gave the screens' rectangles)
/// they touch none of the screens. A box without bounds is not judged.
pub fn is_hidden(bounds: Option<Rect>, screens: &[Rect]) -> bool {
    let Some(b) = bounds else { return false };
    if b.w < MIN_BOX.0 || b.h < MIN_BOX.1 {
        return true;
    }
    !screens.is_empty() && !screens.iter().any(|s| b.x < s.x + s.w && b.x + b.w > s.x && b.y < s.y + s.h && b.y + b.h > s.y)
}

// ---- the policy ----

/// The policy: the list that comes with the app, the person's `left_out` and `let_in`, and the programs claimed by clients of the host.
#[derive(Debug, Clone, Default)]
pub struct Policy {
    left_out: Vec<String>,
    let_in: Vec<String>,
    claims: Vec<Claimed>,
    screens: Vec<Rect>,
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

    /// The screens' rectangles ([`crate::system::System::screens`]), for the boxes that are outside every one.
    pub fn set_screens(&mut self, screens: Vec<Rect>) {
        self.screens = screens;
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
        if b.own_suggestions {
            return alone(Why::OwnSuggestions);
        }
        if names_of(&b.app).iter().any(|n| FIREFOX.iter().any(|p| matches(p, n))) && is_embedding_title(&b.title) {
            return alone(Why::GraylingBox);
        }
        if is_hidden(b.bounds, &self.screens) {
            return alone(Why::Hidden);
        }
        if self.claimed(&b.app) {
            return alone(Why::Claimed);
        }
        let names = names_of(&b.app);
        if names.iter().any(|n| self.left_out.contains(n)) {
            return alone(Why::LeftOut);
        }
        let let_in = names.iter().any(|n| self.let_in.contains(n));
        if let Some(kind) = kind_of(&b.app)
            && !(kind.can_be_let_in() && let_in)
        {
            return alone(Why::Listed(kind));
        }
        // A browser's window that is such a program (Google Docs, Sheets, Slides, Excel on the web): the person lets in the browser.
        if let Some(kind) = title_kind(&b.title)
            && !(kind.can_be_let_in() && let_in)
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
            (app(Some("com.microsoft.edgemac"), None, None), Kind::OwnSuggestions),
            (app(Some("com.microsoft.edgemac.Beta"), None, None), Kind::OwnSuggestions),
            (app(None, Some("msedge"), None), Kind::OwnSuggestions),
            (app(None, Some("msedge.exe"), None), Kind::OwnSuggestions),
            (app(None, Some("microsoft-edge"), Some("microsoft-edge")), Kind::OwnSuggestions),
            (app(None, None, Some("microsoft-edge-stable")), Kind::OwnSuggestions),
            (app(Some("com.microsoft.Word"), None, None), Kind::OwnSuggestions),
            (app(None, Some("WINWORD"), None), Kind::OwnSuggestions),
            (app(Some("com.microsoft.Outlook"), None, None), Kind::OwnSuggestions),
            (app(None, Some("OUTLOOK"), None), Kind::OwnSuggestions),
            (app(None, Some("olk"), None), Kind::OwnSuggestions),
            (app(Some("com.microsoft.Excel"), None, None), Kind::Spreadsheet),
            (app(None, Some("EXCEL"), None), Kind::Spreadsheet),
            (app(Some("com.apple.iWork.Numbers"), None, None), Kind::Spreadsheet),
            (app(Some("com.apple.Numbers"), None, None), Kind::Spreadsheet),
            (app(None, Some("gnumeric"), Some("Gnumeric")), Kind::Spreadsheet),
            (app(None, None, Some("libreoffice-calc")), Kind::Spreadsheet),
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
            app(Some("com.microsoft.Powerpoint"), None, None),
            app(None, Some("firefox"), Some("firefox")),
            app(None, None, Some("libreoffice-writer")),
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
    fn programs_with_predictions_of_their_own_can_be_let_in() {
        let s = Settings::default().merged(&json!({"let_in": ["msedge", "com.microsoft.Excel", "winword"]})).unwrap();
        let mut p = Policy::new();
        p.set_lists(&s);
        let d = |a: App| p.decide(&boxed(a)).left_alone;
        assert_eq!(d(app(None, Some("msedge"), None)), None);
        assert_eq!(d(app(Some("com.microsoft.excel"), None, None)), None);
        assert_eq!(d(app(None, Some("WINWORD"), None)), None);
        assert_eq!(d(app(None, Some("OUTLOOK"), None)), Some(Why::Listed(Kind::OwnSuggestions)));
        assert_eq!(d(app(None, Some("gnumeric"), None)), Some(Why::Listed(Kind::Spreadsheet)));
        assert!(Kind::OwnSuggestions.can_be_let_in() && Kind::Spreadsheet.can_be_let_in());
    }

    #[test]
    fn a_box_that_says_it_completes_by_itself_is_left_alone() {
        let mut b = boxed(app(Some("com.google.Chrome"), None, None));
        assert_eq!(Policy::new().decide(&b).left_alone, None);
        b.own_suggestions = true;
        assert_eq!(Policy::new().decide(&b), Decision { left_alone: Some(Why::OwnSuggestions), keep: false });
        // The person's let_in does not let it in: it is the box that says so, not a program.
        let s = Settings::default().merged(&json!({"let_in": ["com.google.Chrome"]})).unwrap();
        let mut p = Policy::new();
        p.set_lists(&s);
        assert_eq!(p.decide(&b).left_alone, Some(Why::OwnSuggestions));
    }

    #[test]
    fn in_firefox_a_page_with_grayling_in_it_is_found_by_its_title() {
        let firefox = [
            app(Some("org.mozilla.firefox"), None, None),
            app(Some("org.mozilla.firefoxdeveloperedition"), None, None),
            app(None, Some("firefox"), None),
            app(None, Some("firefox.exe"), None),
            app(None, Some("librewolf"), None),
        ];
        let hydor = [
            "Hydor",
            "(3) Hydor",
            "Hydor — Mozilla Firefox",
            "(12) Hydor - Mozilla Firefox",
            "Notes · Hydor",
            "Notes · Hydor — Firefox Developer Edition",
        ];
        let others = [
            "",
            "Hydor, the everything app - GitHub — Mozilla Firefox",
            "Hydor - Wikipedia — Mozilla Firefox",
            "About Hydor — Mozilla Firefox",
            "(x) Hydor",
        ];
        for a in firefox {
            for t in hydor {
                let mut b = boxed(a.clone());
                b.title = t.into();
                assert_eq!(Policy::new().decide(&b).left_alone, Some(Why::GraylingBox), "{t} in {a:?}");
            }
            for t in others {
                let mut b = boxed(a.clone());
                b.title = t.into();
                assert_eq!(Policy::new().decide(&b).left_alone, None, "{t} in {a:?}");
            }
        }
        // Other browsers say themselves which boxes have suggestions (and Hydor's own may be off): there the title decides nothing.
        for a in [app(Some("com.google.Chrome"), None, None), app(Some("com.apple.Safari"), None, None), app(None, Some("chrome"), None)] {
            let mut b = boxed(a);
            b.title = "Hydor - Google Chrome".into();
            assert_eq!(Policy::new().decide(&b).left_alone, None);
        }
    }

    #[test]
    fn web_apps_are_found_by_the_title() {
        let docs = [
            "Untitled document - Google Docs",
            "Untitled document - Google Docs - Google Chrome",
            "Budget – Google Docs — Mozilla Firefox",
            "Unbenanntes Dokument – Google Docs",
            "Documento sin título - Documentos de Google",
            "Documento sem título - Documentos Google - Google Chrome",
            "Document sans titre - Google Docs",
            "Έγγραφο χωρίς τίτλο - Έγγραφα Google",
            "無題のドキュメント - Google ドキュメント",
            "未命名文档 - Google 文档",
            "未命名文件 - Google 文件",
            "Plan - Google Slides",
            "Unbenannte Präsentation – Google Präsentationen",
            "Presentación sin título - Presentaciones de Google",
            "Apresentação sem título - Apresentações Google",
            "Παρουσίαση χωρίς τίτλο - Παρουσιάσεις Google",
            "無題のプレゼンテーション - Google スライド",
            "未命名演示文稿 - Google 幻灯片",
            "未命名簡報 - Google 簡報",
            "Google Docs",
            "GOOGLE  DOCS - Google Chrome",
        ];
        for t in docs {
            assert_eq!(title_kind(t), Some(Kind::OwnSuggestions), "{t}");
        }
        let sheets = [
            "Untitled spreadsheet - Google Sheets",
            "Untitled spreadsheet - Google Sheets - Microsoft Edge",
            "Unbenannte Tabelle – Google Tabellen",
            "Hoja de cálculo sin título - Hojas de cálculo de Google",
            "Planilha sem título - Planilhas Google",
            "Feuille de calcul sans titre - Google Sheets",
            "Υπολογιστικό φύλλο χωρίς τίτλο - Υπολογιστικά φύλλα Google",
            "無題のスプレッドシート - Google スプレッドシート",
            "未命名的电子表格 - Google 表格",
            "未命名試算表 - Google 試算表",
            "Book1 - Excel",
            "Book1.xlsx - Excel Online - Mozilla Firefox",
            "Untitled 1 - LibreOffice Calc",
        ];
        for t in sheets {
            assert_eq!(title_kind(t), Some(Kind::Spreadsheet), "{t}");
        }
        // Only mentioned, in the middle of a title.
        for t in [
            "",
            "How to use Google Docs - Wikipedia - Firefox",
            "Google Docs - Wikipedia",
            "Google Docs vs Google Sheets – a comparison",
            "Google Sheets tips | Blog - Google Chrome",
            "Excel formulas explained - YouTube",
            "Microsoft Excel - Wikipedia — Mozilla Firefox",
            "Docs – Report",
            "Hojas de cálculo de Google: guía - Wikipedia",
            "Ελληνικά – Έγγραφο",
        ] {
            assert_eq!(title_kind(t), None, "{t}");
        }
        let mut b = boxed(app(Some("com.google.Chrome"), None, None));
        b.title = "Untitled document - Google Docs - Google Chrome".into();
        assert_eq!(Policy::new().decide(&b).left_alone, Some(Why::Listed(Kind::OwnSuggestions)));
        b.title = "Untitled spreadsheet - Google Sheets".into();
        assert_eq!(Policy::new().decide(&b).left_alone, Some(Why::Listed(Kind::Spreadsheet)));
        b.title = "How to use Google Docs - Wikipedia - Firefox".into();
        assert_eq!(Policy::new().decide(&b).left_alone, None);
        // The person lets the browser in: Docs and Sheets too.
        let s = Settings::default().merged(&json!({"let_in": ["com.google.Chrome"]})).unwrap();
        let mut p = Policy::new();
        p.set_lists(&s);
        b.title = "Untitled document - Google Docs".into();
        assert_eq!(p.decide(&b).left_alone, None);
    }

    #[test]
    fn a_box_that_cannot_be_seen() {
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let small = [(39.0, 40.0), (600.0, 9.0), (1.0, 1.0), (0.0, 0.0)];
        for (w, h) in small {
            assert!(is_hidden(Some(Rect::new(10.0, 10.0, w, h)), &[]), "{w}x{h}");
            assert!(is_hidden(Some(Rect::new(10.0, 10.0, w, h)), &[screen]), "{w}x{h}");
        }
        assert!(!is_hidden(Some(Rect::new(10.0, 10.0, 40.0, 10.0)), &[]), "exactly the least");
        assert!(!is_hidden(None, &[screen]), "no bounds: not judged");
        assert!(!is_hidden(Some(Rect::new(-5000.0, 10.0, 600.0, 40.0)), &[]), "no screens given: not judged by them");
        // Outside every screen.
        for (x, y) in [(-5000.0, 10.0), (0.0, 5000.0), (1920.0, 10.0), (-600.0, 10.0)] {
            assert!(is_hidden(Some(Rect::new(x, y, 600.0, 40.0)), &[screen]), "{x},{y}");
        }
        // Partly on a screen is seen; on the second screen is seen.
        assert!(!is_hidden(Some(Rect::new(-300.0, 10.0, 600.0, 40.0)), &[screen]));
        let second = Rect::new(1920.0, -200.0, 1280.0, 1024.0);
        assert!(!is_hidden(Some(Rect::new(2000.0, 10.0, 600.0, 40.0)), &[screen, second]));
        assert!(is_hidden(Some(Rect::new(3300.0, 10.0, 600.0, 40.0)), &[screen, second]));
        // Through the policy.
        let mut b = boxed(app(Some("com.apple.TextEdit"), None, None));
        b.bounds = Some(Rect::new(0.0, 0.0, 1.0, 1.0));
        assert_eq!(Policy::new().decide(&b), Decision { left_alone: Some(Why::Hidden), keep: false });
        let mut b = boxed(app(Some("com.apple.TextEdit"), None, None));
        b.bounds = Some(Rect::new(-4000.0, 100.0, 600.0, 40.0));
        let mut p = Policy::new();
        assert_eq!(p.decide(&b).left_alone, None);
        p.set_screens(vec![screen]);
        assert_eq!(p.decide(&b).left_alone, Some(Why::Hidden));
        b.bounds = Some(Rect::new(100.0, 100.0, 600.0, 40.0));
        assert_eq!(p.decide(&b).left_alone, None);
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
