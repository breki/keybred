use gpui::{App, Global, WindowAppearance};

use crate::preferences::ThemePreference;
use crate::terminal::{ColorScheme, TerminalTheme, mix_color};

#[derive(Clone, Copy)]
pub(super) struct UiColors {
    pub(super) scheme: ColorScheme,
    pub(super) background: u32,
    pub(super) panel: u32,
    pub(super) raised: u32,
    pub(super) hover: u32,
    pub(super) selected: u32,
    pub(super) subtle: u32,
    pub(super) border: u32,
    pub(super) foreground: u32,
    pub(super) muted: u32,
    pub(super) accent: u32,
    pub(super) on_accent: u32,
    pub(super) accent_hover: u32,
    pub(super) error: u32,
    pub(super) success: u32,
    pub(super) attention: u32,
}

impl Global for UiColors {}

impl UiColors {
    pub(super) fn resolve(
        preference: ThemePreference,
        appearance: WindowAppearance,
    ) -> Self {
        let dark = match preference {
            ThemePreference::System => matches!(
                appearance,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
            ThemePreference::Dark => true,
            ThemePreference::Light => false,
        };
        if dark { Self::DARK } else { Self::LIGHT }
    }

    pub(super) fn project_border(self, accent: u32) -> u32 {
        mix_color(
            self.border,
            crate::terminal::readable_text(accent, self.panel),
            75,
        )
    }

    const DARK: Self = Self {
        scheme: ColorScheme::Dark,
        background: crate::terminal::BACKGROUND,
        panel: 0x24_25_37,
        raised: 0x31_32_44,
        hover: 0x45_47_5a,
        selected: 0x45_56_78,
        subtle: 0x43_48_60,
        border: 0x54_59_70,
        foreground: 0xcd_d6_f4,
        muted: 0xa6_ad_c8,
        accent: 0x89_b4_fa,
        on_accent: 0x18_18_25,
        accent_hover: 0xb4_be_fe,
        error: 0xf3_8b_a8,
        success: 0xa6_e3_a1,
        attention: 0xfa_b3_87,
    };

    const LIGHT: Self = Self {
        scheme: ColorScheme::Light,
        background: TerminalTheme::LIGHT_BACKGROUND,
        panel: 0xff_ff_ff,
        raised: 0xe9_ed_f5,
        hover: 0xd8_e1_f0,
        selected: 0xc8_da_f4,
        subtle: 0xe2_ea_f6,
        border: 0x88_96_ae,
        foreground: 0x20_2b_40,
        muted: 0x4c_5c_74,
        accent: 0x1e_51_a0,
        on_accent: 0xff_ff_ff,
        accent_hover: 0x16_3d_7e,
        error: 0xa4_25_4c,
        success: 0x16_65_46,
        attention: 0x8c_43_18,
    };
}

pub(super) fn ui_colors(cx: &App) -> UiColors {
    cx.try_global::<UiColors>()
        .copied()
        .unwrap_or(UiColors::DARK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_follows_platform_and_explicit_preferences_override_it() {
        for appearance in [
            WindowAppearance::Light,
            WindowAppearance::VibrantLight,
            WindowAppearance::Dark,
            WindowAppearance::VibrantDark,
        ] {
            let system = UiColors::resolve(ThemePreference::System, appearance);
            assert!(
                system.scheme
                    == if matches!(
                        appearance,
                        WindowAppearance::Dark | WindowAppearance::VibrantDark
                    ) {
                        ColorScheme::Dark
                    } else {
                        ColorScheme::Light
                    }
            );
            let light = UiColors::resolve(ThemePreference::Light, appearance);
            let dark = UiColors::resolve(ThemePreference::Dark, appearance);
            assert!(light.scheme == ColorScheme::Light);
            assert!(dark.scheme == ColorScheme::Dark);
            assert_ne!(
                light.project_border(0x89_b4_fa),
                dark.project_border(0x89_b4_fa)
            );
        }
    }
}
