//! Persisted preferences that do not depend on the desktop toolkit.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const DEFAULT_SIZE: u16 = 20;
const DEFAULT_INTERFACE_SIZE: u16 = 16;
pub(crate) const DEFAULT_LINE_HEIGHT: u16 = 100;
const MIN_SIZE: u16 = 8;
const MAX_SIZE: u16 = 36;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineHeight {
    Percent(u16),
    Pixels(u16),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePreference {
    pub(crate) const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::System => "Follow System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    fn config_value(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct TerminalPreferences {
    pub(crate) family: Option<String>,
    pub(crate) size: u16,
    pub(crate) line_height: LineHeight,
    pub(crate) interface: InterfacePreferences,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InterfacePreferences {
    pub(crate) family: Option<String>,
    pub(crate) size: u16,
    pub(crate) theme: ThemePreference,
}

impl Default for InterfacePreferences {
    fn default() -> Self {
        Self {
            family: None,
            size: DEFAULT_INTERFACE_SIZE,
            theme: ThemePreference::default(),
        }
    }
}

impl Default for TerminalPreferences {
    fn default() -> Self {
        Self {
            family: None,
            size: DEFAULT_SIZE,
            line_height: LineHeight::Percent(DEFAULT_LINE_HEIGHT),
            interface: InterfacePreferences::default(),
        }
    }
}

pub(crate) fn adjust_size(current: u16, delta: i16) -> u16 {
    current
        .saturating_add_signed(delta)
        .clamp(MIN_SIZE, MAX_SIZE)
}

pub(crate) fn adjust_line_height(current: u16, delta: i16) -> u16 {
    current.saturating_add_signed(delta).clamp(50, 250)
}

pub(crate) struct RowMetrics {
    base: f32,
    padded: f32,
    normal: f32,
}

impl RowMetrics {
    pub(crate) fn new(font_size: f32, ascent: f32, descent: f32) -> Self {
        let glyph_height = ascent + descent.abs();
        // Some accents extend past the font's measured ascent.
        let clearance = font_size * 0.1;
        let padded = font_size.max(glyph_height + clearance).ceil();
        Self {
            base: font_size.max(glyph_height).ceil(),
            padded,
            normal: padded + clearance.round(),
        }
    }

    pub(crate) fn height(&self, percent: u16) -> f32 {
        self.normal * (f32::from(percent) / 100.0)
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(crate) fn multiplier(&self, preference: LineHeight) -> u16 {
        match preference {
            LineHeight::Percent(percent) => percent,
            LineHeight::Pixels(extra) => {
                let old_height =
                    (self.base + f32::from(extra)).max(self.padded);
                let percent = old_height / self.normal * 100.0;
                adjust_line_height(percent.round() as u16, 0)
            }
        }
    }
}

pub(crate) struct SizeEntry {
    pub(crate) text: String,
    pub(crate) all_selected: bool,
}

impl SizeEntry {
    pub(crate) fn new(size: u16) -> Self {
        Self {
            text: size.to_string(),
            all_selected: false,
        }
    }

    pub(crate) fn select_all(&mut self) {
        self.all_selected = true;
    }

    pub(crate) fn insert(&mut self, text: &str) {
        if std::mem::take(&mut self.all_selected) {
            self.text.clear();
        }
        self.text.extend(
            text.chars().take(12_usize.saturating_sub(self.text.len())),
        );
    }

    pub(crate) fn backspace(&mut self) {
        if std::mem::take(&mut self.all_selected) {
            self.text.clear();
        } else {
            self.text.pop();
        }
    }

    pub(crate) fn value(&self) -> Option<u16> {
        self.text
            .parse()
            .ok()
            .filter(|size| (MIN_SIZE..=MAX_SIZE).contains(size))
    }
}

impl TerminalPreferences {
    pub(crate) fn load(path: &Path) -> io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(contents) => Ok(Self::decode(&contents)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok(Self::default())
            }
            Err(error) => Err(error),
        }
    }

    pub(crate) fn save(&self, path: &Path) -> io::Result<()> {
        write_config(path, &self.encode())
    }

    fn decode(contents: &str) -> Self {
        let mut preferences = Self::default();
        let mut percent = None;
        let mut extra_pixels = None;
        for line in contents.lines() {
            if let Some(family) = line.strip_prefix("font=")
                && !family.is_empty()
            {
                preferences.family = Some(family.to_owned());
            }
            if let Some(size) = line.strip_prefix("font-size=")
                && let Ok(size) = size.parse()
            {
                preferences.size = adjust_size(size, 0);
            }
            if let Some(family) = line.strip_prefix("app-font=")
                && !family.is_empty()
            {
                preferences.interface.family = Some(family.to_owned());
            }
            if let Some(size) = line.strip_prefix("app-font-size=")
                && let Ok(size) = size.parse()
            {
                preferences.interface.size = adjust_size(size, 0);
            }
            if let Some(value) = line.strip_prefix("theme=")
                && let Some(theme) = ThemePreference::ALL
                    .into_iter()
                    .find(|theme| theme.config_value() == value)
            {
                preferences.interface.theme = theme;
            }
            if let Some(value) = line.strip_prefix("line-height-percent=")
                && let Ok(value) = value.parse()
            {
                percent =
                    Some(LineHeight::Percent(adjust_line_height(value, 0)));
            }
            if let Some(value) = line.strip_prefix("line-spacing=")
                && let Ok(value) = value.parse::<u16>()
            {
                extra_pixels = Some(LineHeight::Pixels(value.min(12)));
            }
        }
        if let Some(line_height) = percent.or(extra_pixels) {
            preferences.line_height = line_height;
        }
        preferences
    }

    fn encode(&self) -> String {
        let line_height = match self.line_height {
            LineHeight::Percent(percent) => {
                format!("line-height-percent={percent}")
            }
            LineHeight::Pixels(extra) => format!("line-spacing={extra}"),
        };
        format!(
            "font={}\nfont-size={}\n{line_height}\napp-font={}\napp-font-size={}\ntheme={}\n",
            self.family.as_deref().unwrap_or_default(),
            self.size,
            self.interface.family.as_deref().unwrap_or_default(),
            self.interface.size,
            self.interface.theme.config_value(),
        )
    }
}

pub(crate) fn write_config(path: &Path, contents: &str) -> io::Result<()> {
    static NEXT_TEMPORARY: AtomicU64 = AtomicU64::new(0);
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    for _ in 0..16 {
        let sequence = NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed);
        let temporary = path
            .with_extension(format!("{}.{sequence}.tmp", std::process::id()));
        let mut file = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                continue;
            }
            Err(error) => return Err(error),
        };
        let written = file.write_all(contents.as_bytes());
        drop(file);
        let result = written.and_then(|()| fs::rename(&temporary, path));
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        return result;
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not create a temporary settings file",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn config_save_leaves_an_existing_temporary_symlink_untouched() {
        let directory = std::env::temp_dir()
            .join(format!("keybred-config-symlink-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let unrelated = directory.join("unrelated");
        fs::write(&unrelated, "keep").unwrap();
        let path = directory.join("terminal.conf");
        let legacy_temp =
            path.with_extension(format!("{}.tmp", std::process::id()));
        std::os::unix::fs::symlink(&unrelated, &legacy_temp).unwrap();

        write_config(&path, "size=20").unwrap();
        let contents = fs::read_to_string(&unrelated).unwrap();
        let is_symlink = fs::symlink_metadata(legacy_temp)
            .is_ok_and(|metadata| metadata.is_symlink());
        fs::remove_dir_all(directory).unwrap();
        assert_eq!(contents, "keep");
        assert!(is_symlink);
    }

    #[test]
    fn line_height_keeps_tightening_below_the_font_metrics() {
        let rows = RowMetrics::new(20.0, 17.0, -6.0);
        assert_eq!(rows.height(100), 27.0);
        assert!(rows.height(94) > rows.height(93));
        assert!(rows.height(85) < 23.0);
        assert_eq!(rows.height(50), 13.5);
        assert!(rows.height(120) > 32.0);
        assert_eq!(
            RowMetrics::new(20.0, 17.0, 6.0).height(85),
            rows.height(85)
        );
        assert_eq!(adjust_line_height(250, 1), 250);
        assert_eq!(adjust_line_height(85, -1), 84);
        assert_eq!(adjust_line_height(50, -1), 50);
    }

    #[test]
    fn legacy_spacing_preserves_the_saved_row_height() {
        let rows = RowMetrics::new(20.0, 17.0, -6.0);
        let legacy = TerminalPreferences::decode("line-spacing=0");
        assert_eq!(
            rows.height(rows.multiplier(legacy.line_height)).round(),
            25.0
        );
        let legacy = TerminalPreferences::decode("line-spacing=5");
        assert_eq!(
            rows.height(rows.multiplier(legacy.line_height)).round(),
            28.0
        );
        let legacy = TerminalPreferences::decode("line-spacing=999");
        assert_eq!(
            rows.height(rows.multiplier(legacy.line_height)).round(),
            35.0
        );
        let current = TerminalPreferences::decode(
            "line-height-percent=95\nline-spacing=5",
        );
        assert_eq!(rows.multiplier(current.line_height), 95);
    }

    #[test]
    fn size_entry_accepts_custom_values_and_rejects_out_of_range_text() {
        let mut entry = SizeEntry::new(15);
        entry.select_all();
        entry.insert("17");
        assert_eq!(entry.value(), Some(17));
        entry.insert("9");
        assert_eq!(entry.value(), None);
        entry.backspace();
        assert_eq!(entry.value(), Some(17));
        entry.select_all();
        entry.insert("36 px");
        assert_eq!(entry.value(), None);
        entry.select_all();
        entry.backspace();
        assert_eq!(entry.value(), None);
    }

    #[test]
    fn theme_preferences_round_trip_and_default_to_system() {
        assert_eq!(
            TerminalPreferences::decode("app-font-size=18")
                .interface
                .theme,
            ThemePreference::System
        );
        for theme in ThemePreference::ALL {
            let mut preferences = TerminalPreferences::default();
            preferences.interface.theme = theme;
            assert_eq!(
                TerminalPreferences::decode(&preferences.encode()),
                preferences
            );
        }
    }

    #[test]
    fn terminal_preferences_reload_the_chosen_family_and_size() {
        let preferences = TerminalPreferences {
            family: Some("Liberation Mono".into()),
            size: 23,
            line_height: LineHeight::Percent(95),
            interface: InterfacePreferences {
                family: Some("DejaVu Sans".into()),
                size: 18,
                theme: ThemePreference::Dark,
            },
        };
        let root = std::env::temp_dir()
            .join(format!("keybred-font-preferences-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let file = root.join("terminal.conf");
        assert_eq!(
            TerminalPreferences::load(&file).unwrap(),
            TerminalPreferences::default()
        );
        preferences.save(&file).unwrap();
        assert_eq!(TerminalPreferences::load(&file).unwrap(), preferences);
        TerminalPreferences::default().save(&file).unwrap();
        assert_eq!(
            TerminalPreferences::load(&file).unwrap(),
            TerminalPreferences::default()
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn invalid_preferences_keep_the_default_and_sizes_stay_usable() {
        assert_eq!(
            TerminalPreferences::decode("font=\nfont-size=invalid"),
            TerminalPreferences::default()
        );
        assert_eq!(TerminalPreferences::decode("font-size=999").size, 36);
        assert_eq!(
            TerminalPreferences::decode("font-size=23").interface.size,
            16
        );
        assert_eq!(
            TerminalPreferences::decode("app-font-size=999")
                .interface
                .size,
            36
        );
        assert_eq!(
            TerminalPreferences::decode("line-height-percent=1").line_height,
            LineHeight::Percent(50)
        );
        assert_eq!(adjust_size(8, -1), 8);
        assert_eq!(adjust_size(16, 1), 17);
    }
}
