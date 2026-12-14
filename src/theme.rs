use ratatui::style::Color;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub struct Base16Scheme {
    pub name: &'static str,
    pub display_name: &'static str,
    pub base: [[u8; 3]; 16],
}

#[derive(Debug)]
pub struct Theme {
    pub name: &'static str,
    /// Human-friendly name shown in the in-app theme picker.
    pub display_name: &'static str,
    pub bg: Color,
    pub bg_alt: Color,
    pub bg_sel: Color,
    pub border_idle: Color,
    pub fg_muted: Color,
    pub fg_dim: Color,
    pub fg: Color,
    pub accent: Color,
    pub error: Color,
    pub warn: Color,
    pub success: Color,
    pub info: Color,
    pub series: [Color; 6],
}

const fn rgb(c: [u8; 3]) -> Color {
    Color::Rgb(c[0], c[1], c[2])
}

impl Theme {
    pub const fn from_scheme(s: &Base16Scheme) -> Self {
        Self {
            name: s.name,
            display_name: s.display_name,
            bg: rgb(s.base[0x00]),
            bg_alt: rgb(s.base[0x01]),
            bg_sel: rgb(s.base[0x02]),
            border_idle: rgb(s.base[0x03]),
            fg_muted: rgb(s.base[0x03]),
            fg_dim: rgb(s.base[0x04]),
            fg: rgb(s.base[0x05]),
            accent: rgb(s.base[0x0D]),
            error: rgb(s.base[0x08]),
            warn: rgb(s.base[0x0A]),
            success: rgb(s.base[0x0B]),
            info: rgb(s.base[0x0C]),
            series: [
                rgb(s.base[0x0D]),
                rgb(s.base[0x0B]),
                rgb(s.base[0x09]),
                rgb(s.base[0x0E]),
                rgb(s.base[0x0C]),
                rgb(s.base[0x0A]),
            ],
        }
    }
}

pub static MOCHA: Base16Scheme = Base16Scheme {
    name: "mocha",
    display_name: "Catppuccin Mocha",
    base: [
        [0x1e, 0x1e, 0x2e],
        [0x18, 0x18, 0x25],
        [0x31, 0x32, 0x44],
        [0x45, 0x47, 0x5a],
        [0x58, 0x5b, 0x70],
        [0xcd, 0xd6, 0xf4],
        [0xf5, 0xe0, 0xdc],
        [0xb4, 0xbe, 0xfe],
        [0xf3, 0x8b, 0xa8],
        [0xfa, 0xb3, 0x87],
        [0xf9, 0xe2, 0xaf],
        [0xa6, 0xe3, 0xa1],
        [0x94, 0xe2, 0xd5],
        [0x89, 0xb4, 0xfa],
        [0xcb, 0xa6, 0xf7],
        [0xf2, 0xcd, 0xcd],
    ],
};

pub static LATTE: Base16Scheme = Base16Scheme {
    name: "latte",
    display_name: "Catppuccin Latte",
    base: [
        [0xef, 0xf1, 0xf5],
        [0xe6, 0xe9, 0xef],
        [0xcc, 0xd0, 0xda],
        [0xbc, 0xc0, 0xcc],
        [0xac, 0xb0, 0xbe],
        [0x4c, 0x4f, 0x69],
        [0xdc, 0x8a, 0x78],
        [0x7c, 0x7f, 0x93],
        [0xd2, 0x0f, 0x39],
        [0xfe, 0x64, 0x0b],
        [0xdf, 0x8e, 0x1d],
        [0x40, 0xa0, 0x2b],
        [0x17, 0x91, 0x99],
        [0x1e, 0x66, 0xf5],
        [0x88, 0x39, 0xef],
        [0xdd, 0x76, 0x78],
    ],
};

pub static FRAPPE: Base16Scheme = Base16Scheme {
    name: "frappe",
    display_name: "Catppuccin Frappé",
    base: [
        [0x30, 0x33, 0x46],
        [0x29, 0x2c, 0x3c],
        [0x41, 0x45, 0x59],
        [0x51, 0x57, 0x6d],
        [0x62, 0x68, 0x80],
        [0xc6, 0xd0, 0xf5],
        [0xf2, 0xd5, 0xcf],
        [0xba, 0xbb, 0xf1],
        [0xe7, 0x82, 0x84],
        [0xef, 0x9f, 0x76],
        [0xe5, 0xc8, 0x90],
        [0xa6, 0xd1, 0x89],
        [0x81, 0xc8, 0xbe],
        [0x8c, 0xaa, 0xee],
        [0xca, 0x9e, 0xe6],
        [0xee, 0xbe, 0xbe],
    ],
};

pub static MACCHIATO: Base16Scheme = Base16Scheme {
    name: "macchiato",
    display_name: "Catppuccin Macchiato",
    base: [
        [0x24, 0x27, 0x3a],
        [0x1e, 0x20, 0x30],
        [0x36, 0x3a, 0x4f],
        [0x49, 0x4d, 0x64],
        [0x5b, 0x60, 0x78],
        [0xca, 0xd3, 0xf5],
        [0xf4, 0xdb, 0xd6],
        [0xb7, 0xbd, 0xf8],
        [0xed, 0x87, 0x96],
        [0xf5, 0xa9, 0x7f],
        [0xee, 0xd4, 0x9f],
        [0xa6, 0xda, 0x95],
        [0x8b, 0xd5, 0xca],
        [0x8a, 0xad, 0xf4],
        [0xc6, 0xa0, 0xf6],
        [0xf0, 0xc6, 0xc6],
    ],
};

pub static GRUVBOX_DARK: Base16Scheme = Base16Scheme {
    name: "gruvbox-dark",
    display_name: "Gruvbox Dark",
    base: [
        [0x28, 0x28, 0x28],
        [0x3c, 0x38, 0x36],
        [0x50, 0x49, 0x45],
        [0x66, 0x5c, 0x54],
        [0xbd, 0xae, 0x93],
        [0xd5, 0xc4, 0xa1],
        [0xeb, 0xdb, 0xb2],
        [0xfb, 0xf1, 0xc7],
        [0xfb, 0x49, 0x34],
        [0xfe, 0x80, 0x19],
        [0xfa, 0xbd, 0x2f],
        [0xb8, 0xbb, 0x26],
        [0x8e, 0xc0, 0x7c],
        [0x83, 0xa5, 0x98],
        [0xd3, 0x86, 0x9b],
        [0xd6, 0x5d, 0x0e],
    ],
};

pub static NORD: Base16Scheme = Base16Scheme {
    name: "nord",
    display_name: "Nord",
    base: [
        [0x2e, 0x34, 0x40],
        [0x3b, 0x42, 0x52],
        [0x43, 0x4c, 0x5e],
        [0x4c, 0x56, 0x6a],
        [0xd8, 0xde, 0xe9],
        [0xe5, 0xe9, 0xf0],
        [0xec, 0xef, 0xf4],
        [0x8f, 0xbc, 0xbb],
        [0xbf, 0x61, 0x6a],
        [0xd0, 0x87, 0x70],
        [0xeb, 0xcb, 0x8b],
        [0xa3, 0xbe, 0x8c],
        [0x88, 0xc0, 0xd0],
        [0x81, 0xa1, 0xc1],
        [0xb4, 0x8e, 0xad],
        [0x5e, 0x81, 0xac],
    ],
};

pub static DRACULA: Base16Scheme = Base16Scheme {
    name: "dracula",
    display_name: "Dracula",
    base: [
        [0x28, 0x29, 0x36],
        [0x3a, 0x3c, 0x4e],
        [0x4d, 0x4f, 0x68],
        [0x62, 0x64, 0x83],
        [0x62, 0x64, 0x83],
        [0xe9, 0xe9, 0xf4],
        [0xf1, 0xf2, 0xf8],
        [0xf7, 0xf7, 0xfb],
        [0xea, 0x51, 0xb2],
        [0xb4, 0x5b, 0xcf],
        [0x00, 0xf7, 0x69],
        [0xeb, 0xff, 0x87],
        [0xa1, 0xef, 0xe4],
        [0x62, 0xd6, 0xe8],
        [0xb4, 0x5b, 0xcf],
        [0x00, 0xf7, 0x69],
    ],
};

pub static SOLARIZED_DARK: Base16Scheme = Base16Scheme {
    name: "solarized-dark",
    display_name: "Solarized Dark",
    base: [
        [0x00, 0x2b, 0x36],
        [0x07, 0x36, 0x42],
        [0x58, 0x6e, 0x75],
        [0x65, 0x7b, 0x83],
        [0x83, 0x94, 0x96],
        [0x93, 0xa1, 0xa1],
        [0xee, 0xe8, 0xd5],
        [0xfd, 0xf6, 0xe3],
        [0xdc, 0x32, 0x2f],
        [0xcb, 0x4b, 0x16],
        [0xb5, 0x89, 0x00],
        [0x85, 0x99, 0x00],
        [0x2a, 0xa1, 0x98],
        [0x26, 0x8b, 0xd2],
        [0x6c, 0x71, 0xc4],
        [0xd3, 0x36, 0x82],
    ],
};

pub static TOKYO_NIGHT: Base16Scheme = Base16Scheme {
    name: "tokyo-night",
    display_name: "Tokyo Night",
    base: [
        [0x1a, 0x1b, 0x26],
        [0x16, 0x16, 0x1e],
        [0x2f, 0x33, 0x49],
        [0x44, 0x4b, 0x6a],
        [0x78, 0x7c, 0x99],
        [0xa9, 0xb1, 0xd6],
        [0xcb, 0xcc, 0xd1],
        [0xd5, 0xd6, 0xdb],
        [0xc0, 0xca, 0xf5],
        [0xa9, 0xb1, 0xd6],
        [0x0d, 0xb9, 0xd7],
        [0x9e, 0xce, 0x6a],
        [0xb4, 0xf9, 0xf8],
        [0x2a, 0xc3, 0xde],
        [0xbb, 0x9a, 0xf7],
        [0xf7, 0x76, 0x8e],
    ],
};

fn builtin_themes() -> Vec<Theme> {
    [
        &MOCHA,
        &LATTE,
        &FRAPPE,
        &MACCHIATO,
        &GRUVBOX_DARK,
        &NORD,
        &DRACULA,
        &SOLARIZED_DARK,
        &TOKYO_NIGHT,
    ]
    .iter()
    .map(|s| Theme::from_scheme(s))
    .collect()
}

static THEMES: OnceLock<Vec<Theme>> = OnceLock::new();

/// Every theme the picker and `--theme` know: the built-ins, then the user's own
/// once `install_custom_themes` has run.
pub fn list_themes() -> &'static [Theme] {
    THEMES.get_or_init(builtin_themes)
}

/// Add the user's themes to the list. `main` calls it once, before the first
/// `list_themes`; a later call changes nothing, because every `&'static Theme`
/// handed out so far points into the list.
pub fn install_custom_themes(custom: Vec<Theme>) {
    let _ = THEMES.set(merge_themes(builtin_themes(), custom));
}

/// A custom theme with the name of an earlier one replaces it in place, so a user
/// can restyle a built-in and the picker keeps its order.
fn merge_themes(mut themes: Vec<Theme>, custom: Vec<Theme>) -> Vec<Theme> {
    for theme in custom {
        match themes.iter_mut().find(|t| t.name == theme.name) {
            Some(slot) => *slot = theme,
            None => themes.push(theme),
        }
    }
    themes
}

pub fn theme_by_name(name: &str) -> Option<&'static Theme> {
    list_themes().iter().find(|t| t.name == name)
}

pub fn default_theme() -> &'static Theme {
    theme_by_name("mocha").expect("mocha is always present")
}

pub fn theme_names_csv() -> String {
    list_themes()
        .iter()
        .map(|t| t.name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Where custom themes live: one `<name>.toml` per theme.
pub fn themes_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|p| p.join("cuadro").join("themes"))
}

fn parse_hex(value: &str) -> Option<[u8; 3]> {
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// Build a theme from a Base16 palette written in TOML: the sixteen colours
/// `base00` … `base0F` as `"#rrggbb"`, at the top level or under `[palette]`, and
/// an optional `name` for the picker. `name` here is what `--theme` takes.
pub fn parse_theme(name: &str, contents: &str) -> Result<Theme, String> {
    let table: toml::Table = contents.parse().map_err(|e: toml::de::Error| {
        // Only the message: the source excerpt toml adds would spread over several lines.
        e.message().to_string()
    })?;
    let palette = match table.get("palette") {
        Some(toml::Value::Table(palette)) => palette,
        Some(_) => return Err("palette must be a table".to_string()),
        None => &table,
    };
    let mut base = [[0u8; 3]; 16];
    for (i, slot) in base.iter_mut().enumerate() {
        let key = format!("base{:02X}", i);
        // Base16 files in the wild write the last digit in either case.
        let value = palette
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&key))
            .map(|(_, v)| v)
            .ok_or_else(|| format!("{} is missing", key))?;
        *slot = value
            .as_str()
            .and_then(parse_hex)
            .ok_or_else(|| format!("{} must be a colour like \"#1e1e2e\"", key))?;
    }
    let display_name = match table.get("name") {
        Some(toml::Value::String(display_name)) => display_name.as_str(),
        Some(_) => return Err("name must be a string".to_string()),
        None => name,
    };
    // A `Theme` lives as long as the program and is loaded once, so its two
    // names can be leaked rather than making every built-in own a `String`.
    Ok(Theme::from_scheme(&Base16Scheme {
        name: Box::leak(name.to_string().into_boxed_str()),
        display_name: Box::leak(display_name.to_string().into_boxed_str()),
        base,
    }))
}

/// Load one theme file. The theme is named after the file: `flexoki.toml` is `flexoki`.
pub fn load_theme_file(path: &Path) -> Result<Theme, String> {
    let fail = |reason: String| format!("theme file {}: {}", path.display(), reason);
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .ok_or_else(|| fail("the file name is not a usable theme name".to_string()))?;
    let contents = std::fs::read_to_string(path).map_err(|e| fail(e.to_string()))?;
    parse_theme(name, &contents).map_err(fail)
}

/// What `collect_custom_themes` found.
#[derive(Debug, Default)]
pub struct CustomThemes {
    pub themes: Vec<Theme>,
    /// Files in the themes directory that could not be used. They are skipped
    /// rather than fatal: one bad file must not stop cuadro from starting.
    pub warnings: Vec<String>,
    /// `--theme`, with a path replaced by the name of the theme it loaded.
    pub cli: Option<String>,
    /// `CUADRO_THEME`, likewise.
    pub env: Option<String>,
}

/// A `--theme` / `CUADRO_THEME` value that names a file rather than a theme.
fn is_theme_path(value: &str) -> bool {
    value.ends_with(".toml")
}

/// Gather the user's themes: every `*.toml` in `dir`, in file-name order, then the
/// file `cli` or `env` points at when the one in use is a path. Such a file is
/// asked for by name, so failing to load it is an error, not a warning.
pub fn collect_custom_themes(
    dir: Option<&Path>,
    cli: Option<&str>,
    env: Option<String>,
) -> Result<CustomThemes, String> {
    let mut found = CustomThemes {
        cli: cli.map(str::to_string),
        env,
        ..Default::default()
    };

    let mut files: Vec<PathBuf> = dir
        .and_then(|dir| std::fs::read_dir(dir).ok())
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml") && path.is_file())
        .collect();
    files.sort();
    for path in files {
        match load_theme_file(&path) {
            Ok(theme) => found.themes.push(theme),
            Err(e) => found.warnings.push(e),
        }
    }

    // `resolve_theme` ignores the environment when `--theme` is given, so a
    // stale path there must not be an error either.
    let chosen = if found.cli.is_some() {
        &mut found.cli
    } else {
        &mut found.env
    };
    if let Some(value) = chosen.as_mut().filter(|v| is_theme_path(v)) {
        let theme = load_theme_file(Path::new(value.as_str()))?;
        *value = theme.name.to_string();
        found.themes.push(theme);
    }
    Ok(found)
}

/// What `T` kept: one theme for the screen in light mode and one for dark mode. `theme`
/// is the single theme of older versions, and of systems where cuadro cannot tell.
#[derive(serde::Deserialize, serde::Serialize, Default, Debug, PartialEq)]
pub struct StateFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_light: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_dark: Option<String>,
}

pub fn state_path() -> Option<PathBuf> {
    dirs::config_dir().map(|p| p.join("cuadro").join("state.toml"))
}

pub fn read_state_at(path: &Path) -> StateFile {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|contents| toml::from_str(&contents).ok())
        .unwrap_or_default()
}

/// Keep the theme picked with `T`: for the light or the dark screen when cuadro
/// follows them, else as the one theme. What was kept for the other is left alone.
pub fn write_state_theme_at(
    path: &Path,
    name: &str,
    appearance: Option<Appearance>,
) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut state = read_state_at(path);
    let slot = match appearance {
        Some(Appearance::Light) => &mut state.theme_light,
        Some(Appearance::Dark) => &mut state.theme_dark,
        None => &mut state.theme,
    };
    *slot = Some(name.to_string());
    let s = toml::to_string(&state).map_err(std::io::Error::other)?;
    std::fs::write(path, s)
}

/// Whether the screen is light or dark: the system's setting (macOS), which the
/// terminal follows too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

impl Appearance {
    pub fn label(self) -> &'static str {
        match self {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }
}

/// The system's light or dark setting, or `None` where cuadro cannot read one.
/// `CUADRO_APPEARANCE=light` (or `dark`) sets it, for a system cuadro cannot read.
pub fn system_appearance() -> Option<Appearance> {
    match std::env::var("CUADRO_APPEARANCE").ok().as_deref() {
        Some("light") => return Some(Appearance::Light),
        Some("dark") => return Some(Appearance::Dark),
        _ => {}
    }
    if cfg!(target_os = "macos") {
        // The key is there in dark mode only; in light mode the command fails.
        let out = std::process::Command::new("defaults")
            .args(["read", "-g", "AppleInterfaceStyle"])
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        let dark = String::from_utf8_lossy(&out.stdout).trim() == "Dark";
        return Some(if dark {
            Appearance::Dark
        } else {
            Appearance::Light
        });
    }
    None
}

/// Whether a theme is a light one, by how bright its background is.
pub fn is_light(theme: &Theme) -> bool {
    match theme.bg {
        Color::Rgb(r, g, b) => 0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64 > 128.0,
        _ => false,
    }
}

/// A theme for each appearance, and which one is on screen. cuadro follows the system
/// with it when no theme was asked for by name (`--theme`, `CUADRO_THEME`).
#[derive(Debug)]
pub struct Follow {
    pub light: &'static Theme,
    pub dark: &'static Theme,
    pub now: Appearance,
    checked: std::time::Instant,
}

impl Follow {
    pub fn new(light: &'static Theme, dark: &'static Theme, now: Appearance) -> Self {
        Follow {
            light,
            dark,
            now,
            checked: std::time::Instant::now(),
        }
    }

    /// The theme for the appearance on screen.
    pub fn theme(&self) -> &'static Theme {
        match self.now {
            Appearance::Light => self.light,
            Appearance::Dark => self.dark,
        }
    }

    /// A theme picked for the appearance on screen: it becomes that appearance's.
    pub fn keep(&mut self, theme: &'static Theme) {
        match self.now {
            Appearance::Light => self.light = theme,
            Appearance::Dark => self.dark = theme,
        }
    }

    /// Read the appearance again when `every` has passed since the last look, and
    /// return the theme to switch to when it changed.
    pub fn check(
        &mut self,
        every: std::time::Duration,
        read: impl FnOnce() -> Option<Appearance>,
    ) -> Option<&'static Theme> {
        if self.checked.elapsed() < every {
            return None;
        }
        self.checked = std::time::Instant::now();
        match read() {
            Some(now) if now != self.now => {
                self.now = now;
                Some(self.theme())
            }
            _ => None,
        }
    }
}

/// The two themes to follow the system with. For each: the one kept with `T`, else the
/// one given (`--light-theme`, `--dark-theme`), else the single theme of older versions
/// when it suits, else `latte` and the default.
pub fn follow_pair(
    state: &StateFile,
    light: Option<&str>,
    dark: Option<&str>,
) -> Result<(&'static Theme, &'static Theme), String> {
    let named = |name: &str| {
        theme_by_name(name)
            .ok_or_else(|| format!("unknown theme: {} (try: {})", name, theme_names_csv()))
    };
    let old = state.theme.as_deref().and_then(theme_by_name);
    let pick = |kept: &Option<String>, given: Option<&str>, want_light: bool, fallback: &str| {
        if let Some(t) = kept.as_deref().and_then(theme_by_name) {
            return Ok(t);
        }
        if let Some(name) = given {
            return named(name);
        }
        if let Some(t) = old.filter(|t| is_light(t) == want_light) {
            return Ok(t);
        }
        named(fallback)
    };
    Ok((
        pick(&state.theme_light, light, true, "latte")?,
        pick(&state.theme_dark, dark, false, default_theme().name)?,
    ))
}

pub fn resolve_theme(
    cli: Option<&str>,
    env: Option<String>,
    state: Option<String>,
) -> Result<&'static Theme, String> {
    if let Some(name) = cli {
        return theme_by_name(name)
            .ok_or_else(|| format!("unknown theme: {} (try: {})", name, theme_names_csv()));
    }
    if let Some(name) = env {
        return theme_by_name(&name)
            .ok_or_else(|| format!("unknown theme: {} (try: {})", name, theme_names_csv()));
    }
    if let Some(name) = state {
        if let Some(t) = theme_by_name(&name) {
            return Ok(t);
        }
    }
    Ok(default_theme())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mocha_loads_with_all_slots_populated() {
        let t = Theme::from_scheme(&MOCHA);
        assert_eq!(t.name, "mocha");
        assert_eq!(t.display_name, "Catppuccin Mocha");
        assert_eq!(t.bg, Color::Rgb(0x1e, 0x1e, 0x2e));
        assert_eq!(t.fg, Color::Rgb(0xcd, 0xd6, 0xf4));
        assert_eq!(t.accent, Color::Rgb(0x89, 0xb4, 0xfa));
        assert_eq!(t.error, Color::Rgb(0xf3, 0x8b, 0xa8));
        for s in t.series.iter() {
            assert!(matches!(s, Color::Rgb(_, _, _)));
        }
    }

    #[test]
    fn all_nine_builtins_load() {
        let names = [
            "mocha",
            "latte",
            "frappe",
            "macchiato",
            "gruvbox-dark",
            "nord",
            "dracula",
            "solarized-dark",
            "tokyo-night",
        ];
        for &n in &names {
            let scheme = match n {
                "mocha" => &MOCHA,
                "latte" => &LATTE,
                "frappe" => &FRAPPE,
                "macchiato" => &MACCHIATO,
                "gruvbox-dark" => &GRUVBOX_DARK,
                "nord" => &NORD,
                "dracula" => &DRACULA,
                "solarized-dark" => &SOLARIZED_DARK,
                "tokyo-night" => &TOKYO_NIGHT,
                _ => unreachable!(),
            };
            let t = Theme::from_scheme(scheme);
            assert_eq!(t.name, n, "name field for {}", n);
            assert_ne!(t.bg, t.fg, "bg == fg for {}", n);
        }
    }

    #[test]
    fn theme_by_name_returns_known() {
        assert_eq!(theme_by_name("mocha").map(|t| t.name), Some("mocha"));
        assert_eq!(theme_by_name("nord").map(|t| t.name), Some("nord"));
        assert_eq!(
            theme_by_name("gruvbox-dark").map(|t| t.name),
            Some("gruvbox-dark")
        );
    }

    #[test]
    fn theme_by_name_returns_none_for_unknown() {
        assert!(theme_by_name("does-not-exist").is_none());
        assert!(theme_by_name("").is_none());
    }

    /// A complete palette; `base00` is the background and `base05` the text.
    const PALETTE: &str = r##"
base00 = "#100f0f"
base01 = "#1c1b1a"
base02 = "#282726"
base03 = "#575653"
base04 = "#878580"
base05 = "#cecdc3"
base06 = "#e6e4d9"
base07 = "#fffcf0"
base08 = "#d14d41"
base09 = "#da702c"
base0A = "#d0a215"
base0B = "#879a39"
base0C = "#3aa99f"
base0D = "#4385be"
base0E = "#8b7ec8"
base0F = "#ce5d97"
"##;

    #[test]
    fn parse_theme_reads_a_flat_palette() {
        let t = parse_theme("flexoki", &format!("name = \"Flexoki Dark\"\n{}", PALETTE)).unwrap();
        assert_eq!(t.name, "flexoki");
        assert_eq!(t.display_name, "Flexoki Dark");
        assert_eq!(t.bg, Color::Rgb(0x10, 0x0f, 0x0f));
        assert_eq!(t.fg, Color::Rgb(0xce, 0xcd, 0xc3));
        assert_eq!(t.accent, Color::Rgb(0x43, 0x85, 0xbe));
        assert_eq!(t.error, Color::Rgb(0xd1, 0x4d, 0x41));
    }

    #[test]
    fn parse_theme_reads_a_palette_table() {
        let t = parse_theme("mine", &format!("[palette]\n{}", PALETTE)).unwrap();
        assert_eq!(t.bg, Color::Rgb(0x10, 0x0f, 0x0f));
        assert_eq!(t.success, Color::Rgb(0x87, 0x9a, 0x39));
    }

    #[test]
    fn parse_theme_without_a_name_shows_the_file_name() {
        let t = parse_theme("mine", PALETTE).unwrap();
        assert_eq!(t.display_name, "mine");
    }

    #[test]
    fn parse_theme_accepts_bare_hex_and_either_case() {
        let contents = PALETTE
            .replace("base0A = \"#d0a215\"", "base0a = \"D0A215\"")
            .replace("base0F", "base0f");
        let t = parse_theme("mine", &contents).unwrap();
        assert_eq!(t.warn, Color::Rgb(0xd0, 0xa2, 0x15));
    }

    #[test]
    fn parse_theme_names_the_missing_colour() {
        let contents = PALETTE.replace("base0C = \"#3aa99f\"\n", "");
        let err = parse_theme("mine", &contents).unwrap_err();
        assert_eq!(err, "base0C is missing");
    }

    #[test]
    fn parse_theme_rejects_a_bad_colour() {
        for bad in [
            "\"#3aa99\"",
            "\"#3aa99g\"",
            "\"teal\"",
            "12",
            "\"#3aa99ff\"",
        ] {
            let contents = PALETTE.replace("\"#3aa99f\"", bad);
            let err = parse_theme("mine", &contents).unwrap_err();
            assert!(
                err.starts_with("base0C must be a colour"),
                "{}: {}",
                bad,
                err
            );
        }
    }

    #[test]
    fn parse_theme_rejects_malformed_toml() {
        assert!(parse_theme("mine", "this is not valid toml ::: !!!").is_err());
    }

    #[test]
    fn load_theme_file_names_the_theme_after_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flexoki-dark.toml");
        std::fs::write(&path, PALETTE).unwrap();
        assert_eq!(load_theme_file(&path).unwrap().name, "flexoki-dark");
    }

    #[test]
    fn load_theme_file_error_names_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.toml");
        std::fs::write(&path, "base00 = \"#000000\"").unwrap();
        let err = load_theme_file(&path).unwrap_err();
        assert!(err.contains("broken.toml"), "{}", err);
        assert!(err.contains("base01 is missing"), "{}", err);
        assert!(load_theme_file(&dir.path().join("absent.toml")).is_err());
    }

    #[test]
    fn collect_reads_the_directory_in_name_order_and_skips_bad_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("zebra.toml"), PALETTE).unwrap();
        std::fs::write(dir.path().join("apple.toml"), PALETTE).unwrap();
        std::fs::write(dir.path().join("broken.toml"), "base00 = 1").unwrap();
        std::fs::write(dir.path().join("notes.txt"), "not a theme").unwrap();
        let found = collect_custom_themes(Some(dir.path()), None, None).unwrap();
        let names: Vec<&str> = found.themes.iter().map(|t| t.name).collect();
        assert_eq!(names, ["apple", "zebra"]);
        assert_eq!(found.warnings.len(), 1);
        assert!(found.warnings[0].contains("broken.toml"));
    }

    #[test]
    fn collect_without_a_directory_finds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let absent = dir.path().join("themes");
        let found = collect_custom_themes(Some(&absent), Some("nord"), None).unwrap();
        assert!(found.themes.is_empty());
        assert!(found.warnings.is_empty());
        assert_eq!(found.cli.as_deref(), Some("nord"));
        assert!(collect_custom_themes(None, None, None)
            .unwrap()
            .themes
            .is_empty());
    }

    #[test]
    fn collect_loads_a_cli_path_and_returns_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("paper.toml");
        std::fs::write(&path, PALETTE).unwrap();
        let found = collect_custom_themes(None, path.to_str(), Some("nord".into())).unwrap();
        assert_eq!(found.cli.as_deref(), Some("paper"));
        assert_eq!(found.env.as_deref(), Some("nord"));
        assert_eq!(found.themes.len(), 1);
    }

    #[test]
    fn collect_loads_an_env_path_only_when_no_cli_theme_is_given() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("paper.toml");
        std::fs::write(&path, PALETTE).unwrap();
        let env = path.to_str().map(str::to_string);

        let found = collect_custom_themes(None, None, env.clone()).unwrap();
        assert_eq!(found.env.as_deref(), Some("paper"));
        assert_eq!(found.themes.len(), 1);

        // `--theme` wins, so the environment is left alone — even a path that is gone.
        let gone = dir.path().join("gone.toml").to_str().map(str::to_string);
        let found = collect_custom_themes(None, Some("nord"), gone.clone()).unwrap();
        assert!(found.themes.is_empty());
        assert_eq!(found.env, gone);
    }

    #[test]
    fn collect_fails_when_the_named_file_cannot_be_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gone.toml");
        let err = collect_custom_themes(None, path.to_str(), None).unwrap_err();
        assert!(err.contains("gone.toml"), "{}", err);
    }

    #[test]
    fn merge_appends_new_themes_and_replaces_same_names_in_place() {
        let mine = parse_theme("mine", PALETTE).unwrap();
        let nord = parse_theme("nord", PALETTE).unwrap();
        let merged = merge_themes(builtin_themes(), vec![mine, nord]);
        let names: Vec<&str> = merged.iter().map(|t| t.name).collect();
        assert_eq!(names.len(), 10);
        assert_eq!(names.last(), Some(&"mine"));
        assert_eq!(names[5], "nord");
        assert_eq!(merged[5].bg, Color::Rgb(0x10, 0x0f, 0x0f));
    }

    #[test]
    fn list_themes_returns_all_nine() {
        let names: Vec<&str> = list_themes().iter().map(|t| t.name).collect();
        assert_eq!(names.len(), 9);
        assert!(names.contains(&"mocha"));
        assert!(names.contains(&"tokyo-night"));
    }

    #[test]
    fn theme_names_alphabetical_helper_returns_csv() {
        let csv = theme_names_csv();
        assert!(csv.contains("mocha"));
        assert!(csv.contains("nord"));
        assert!(csv.contains(", "));
    }

    #[test]
    fn default_theme_is_mocha() {
        assert_eq!(default_theme().name, "mocha");
    }

    #[test]
    fn read_state_returns_none_for_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        assert!(read_state_at(&path).theme.is_none());
    }

    #[test]
    fn read_state_returns_none_for_malformed_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        std::fs::write(&path, "this is not valid toml ::: !!!").unwrap();
        assert!(read_state_at(&path).theme.is_none());
    }

    #[test]
    fn write_then_read_state_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        write_state_theme_at(&path, "nord", None).unwrap();
        assert_eq!(read_state_at(&path).theme.as_deref(), Some("nord"));
    }

    #[test]
    fn a_theme_kept_for_light_or_dark_leaves_the_other_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        // An older file with the one theme.
        std::fs::write(&path, "theme = \"nord\"\n").unwrap();
        write_state_theme_at(&path, "latte", Some(Appearance::Light)).unwrap();
        write_state_theme_at(&path, "dracula", Some(Appearance::Dark)).unwrap();
        let state = read_state_at(&path);
        assert_eq!(state.theme.as_deref(), Some("nord"));
        assert_eq!(state.theme_light.as_deref(), Some("latte"));
        assert_eq!(state.theme_dark.as_deref(), Some("dracula"));
    }

    #[test]
    fn the_pair_prefers_what_t_kept_then_what_was_given_then_the_old_theme() {
        let none = StateFile::default();
        let (l, d) = follow_pair(&none, None, None).unwrap();
        assert_eq!((l.name, d.name), ("latte", "mocha"));
        let (l, d) = follow_pair(&none, Some("latte"), Some("nord")).unwrap();
        assert_eq!((l.name, d.name), ("latte", "nord"));
        // The single theme of an older version is used where it suits: nord is dark.
        let old = StateFile {
            theme: Some("nord".into()),
            ..StateFile::default()
        };
        let (l, d) = follow_pair(&old, None, None).unwrap();
        assert_eq!((l.name, d.name), ("latte", "nord"));
        let kept = StateFile {
            theme_dark: Some("dracula".into()),
            ..StateFile::default()
        };
        let (_, d) = follow_pair(&kept, None, Some("nord")).unwrap();
        assert_eq!(d.name, "dracula");
        assert!(follow_pair(&none, Some("nope"), None).is_err());
        assert!(is_light(theme_by_name("latte").unwrap()));
        assert!(!is_light(theme_by_name("mocha").unwrap()));
    }

    #[test]
    fn following_switches_when_the_appearance_changes_and_keeps_a_picked_theme() {
        let (light, dark) = (
            theme_by_name("latte").unwrap(),
            theme_by_name("mocha").unwrap(),
        );
        let mut follow = Follow::new(light, dark, Appearance::Dark);
        let now = std::time::Duration::ZERO;
        assert!(follow.check(now, || Some(Appearance::Dark)).is_none());
        assert_eq!(
            follow
                .check(now, || Some(Appearance::Light))
                .map(|t| t.name),
            Some("latte")
        );
        // Not read again before the time has passed.
        assert!(follow
            .check(std::time::Duration::from_secs(60), || Some(
                Appearance::Dark
            ))
            .is_none());
        follow.keep(theme_by_name("nord").unwrap());
        assert_eq!(follow.light.name, "nord");
        assert_eq!(follow.dark.name, "mocha");
    }

    #[test]
    fn write_state_creates_parent_directory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("dir").join("state.toml");
        write_state_theme_at(&path, "dracula", None).unwrap();
        assert!(path.exists());
        assert_eq!(read_state_at(&path).theme.as_deref(), Some("dracula"));
    }

    #[test]
    fn resolve_uses_cli_arg_when_provided() {
        let result = resolve_theme(Some("nord"), Some("dracula".into()), Some("latte".into()));
        assert!(result.is_ok());
        assert_eq!(result.unwrap().name, "nord");
    }

    #[test]
    fn resolve_falls_back_to_env_when_no_cli() {
        let result = resolve_theme(None, Some("dracula".into()), Some("latte".into()));
        assert!(result.is_ok());
        assert_eq!(result.unwrap().name, "dracula");
    }

    #[test]
    fn resolve_falls_back_to_state_when_no_cli_or_env() {
        let result = resolve_theme(None, None, Some("latte".into()));
        assert!(result.is_ok());
        assert_eq!(result.unwrap().name, "latte");
    }

    #[test]
    fn resolve_falls_back_to_default_when_nothing_provided() {
        let result = resolve_theme(None, None, None);
        assert!(result.is_ok());
        assert_eq!(result.unwrap().name, "mocha");
    }

    #[test]
    fn resolve_unknown_cli_returns_error() {
        let result = resolve_theme(Some("nonsense"), None, None);
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.contains("unknown theme: nonsense"));
        assert!(
            err.contains("mocha"),
            "error should list valid themes, got: {}",
            err
        );
    }

    #[test]
    fn resolve_unknown_env_returns_error() {
        let result = resolve_theme(None, Some("nonsense".into()), None);
        assert!(result.is_err());
    }

    #[test]
    fn resolve_unknown_state_falls_back_to_default() {
        let result = resolve_theme(None, None, Some("stale-name".into()));
        assert!(result.is_ok());
        assert_eq!(result.unwrap().name, "mocha");
    }
}
