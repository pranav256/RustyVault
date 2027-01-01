use eframe::egui::{self, Color32};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    #[serde(alias = "arcade-cabinet")]
    InkLemon,
    CandyCloud,
    Blueprint,
    TypeFoundry,
}

impl Theme {
    pub const ALL: [Self; 4] = [
        Self::InkLemon,
        Self::CandyCloud,
        Self::Blueprint,
        Self::TypeFoundry,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::InkLemon => "ink-lemon",
            Self::CandyCloud => "candy-cloud",
            Self::Blueprint => "blueprint",
            Self::TypeFoundry => "type-foundry",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::InkLemon => "Ink & Lemon",
            Self::CandyCloud => "Candy Cloud",
            Self::Blueprint => "Blueprint",
            Self::TypeFoundry => "Type Foundry",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::InkLemon => "Lemon accents, crisp outlines and offset shadows.",
            Self::CandyCloud => "Soft violet, pink controls and a rounded collection shelf.",
            Self::Blueprint => "A drawing grid, fine outlines and technical type.",
            Self::TypeFoundry => "Large headlines, oxblood accents and a ruled index.",
        }
    }

    pub fn radius(self) -> f32 {
        match self {
            Self::CandyCloud => 18.0,
            Self::InkLemon => 3.0,
            Self::Blueprint | Self::TypeFoundry => 0.0,
        }
    }

    pub fn stroke_width(self) -> f32 {
        match self {
            Self::InkLemon => 2.0,
            Self::CandyCloud => 0.0,
            Self::Blueprint | Self::TypeFoundry => 1.0,
        }
    }

    pub fn monospace(self) -> bool {
        self == Self::Blueprint
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: Theme,
    pub dark: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            dark: true,
        }
    }
}

impl Appearance {
    pub fn parse(value: &str) -> Self {
        match value.trim() {
            "light" => Self {
                dark: false,
                ..Self::default()
            },
            "dark" => Self::default(),
            value => serde_json::from_str(value).unwrap_or_default(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub theme: Theme,
    pub background: Color32,
    pub surface: Color32,
    pub warm: Color32,
    pub foreground: Color32,
    pub secondary: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub brand: Color32,
    pub success: Color32,
    pub control_border: Color32,
    pub action: Color32,
    pub action_on: Color32,
    pub border: Color32,
    pub danger: Color32,
}

fn rgb(value: u32) -> Color32 {
    Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

pub fn contrast(a: Color32, b: Color32) -> f32 {
    let luminance = |color: Color32| {
        let channels = [color.r(), color.g(), color.b()].map(|channel| {
            let value = f32::from(channel) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        });
        channels[0] * 0.2126 + channels[1] * 0.7152 + channels[2] * 0.0722
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

// Preserve source hues while making small text readable on native opaque surfaces.
fn readable(color: Color32, target: Color32, backgrounds: &[Color32]) -> Color32 {
    for step in 0..=100 {
        let amount = step as f32 / 100.0;
        let mix =
            |a: u8, b: u8| (f32::from(a) * (1.0 - amount) + f32::from(b) * amount).round() as u8;
        let candidate = Color32::from_rgb(
            mix(color.r(), target.r()),
            mix(color.g(), target.g()),
            mix(color.b(), target.b()),
        );
        if backgrounds
            .iter()
            .all(|background| contrast(candidate, *background) >= 4.5)
        {
            return candidate;
        }
    }
    target
}

impl Palette {
    pub fn new(appearance: Appearance) -> Self {
        let Appearance { theme, dark } = appearance;
        // background, surface, selection, text, secondary, muted, action, link, border, danger
        let roles = match (theme, dark) {
            (Theme::InkLemon, true) => [
                0x17180f, 0x23251a, 0x383a1b, 0xfff9df, 0xd8d7bb, 0xb0b296, 0xf7df38, 0xc8b6ee,
                0x939575, 0xffa698,
            ],
            (Theme::InkLemon, false) => [
                0xfff7de, 0xfffdf4, 0xf3e9a5, 0x17170e, 0x4e4d36, 0x5e5c44, 0xf7df38, 0x59419b,
                0x393725, 0xa32424,
            ],
            (Theme::CandyCloud, true) => [
                0x21133e, 0x352153, 0x54315c, 0xfff4ff, 0xe4d3f6, 0xd2bfeb, 0xff9acb, 0x85f0dc,
                0x9474b2, 0xffb4ac,
            ],
            (Theme::CandyCloud, false) => [
                0xf8f0ff, 0xfffbff, 0xf0def4, 0x321b48, 0x58346b, 0x705580, 0xa82969, 0x176958,
                0x936d9f, 0xaa253a,
            ],
            (Theme::Blueprint, true) => [
                0x152e70, 0x203d85, 0x304d91, 0xf5f7ff, 0xe0e7ff, 0xd0dcff, 0xffec82, 0xe8b4ff,
                0x91b4ff, 0xffc4bb,
            ],
            (Theme::Blueprint, false) => [
                0xeef4ff, 0xf9fbff, 0xdbe6ff, 0x122a63, 0x2a4474, 0x3c5483, 0x20489f, 0x6e3b91,
                0x5876b3, 0xa52c32,
            ],
            (Theme::TypeFoundry, true) => [
                0x201a18, 0x2e2522, 0x49312b, 0xf9f3e9, 0xdfd0c3, 0xc6b2a4, 0xf39c86, 0xf2d269,
                0x8f776b, 0xffb4a4,
            ],
            (Theme::TypeFoundry, false) => [
                0xf9f3e9, 0xeee6d9, 0xe7d8c9, 0x211b18, 0x57483f, 0x6a5a51, 0xb83223, 0x884025,
                0x7f6c61, 0xaa2424,
            ],
        };
        let [background, surface, warm, foreground, secondary, muted, action, accent, border, danger] =
            roles.map(rgb);
        let target = if dark { Color32::WHITE } else { Color32::BLACK };
        let backgrounds = [background, surface, warm];
        let brand = readable(action, target, &backgrounds);
        let accent = readable(accent, target, &backgrounds);
        let success = readable(
            rgb(if dark { 0x5fc992 } else { 0x187349 }),
            target,
            &backgrounds,
        );
        let action_on = if contrast(Color32::WHITE, action) >= 4.5 {
            Color32::WHITE
        } else {
            Color32::BLACK
        };
        Self {
            theme,
            background,
            surface,
            warm,
            foreground: readable(foreground, target, &backgrounds),
            border,
            accent,
            brand,
            success,
            control_border: readable(border, target, &[background, surface]),
            action,
            action_on,
            secondary: readable(secondary, target, &backgrounds),
            muted: readable(muted, target, &backgrounds),
            danger: readable(danger, target, &backgrounds),
        }
    }

    pub fn get(ctx: &egui::Context) -> Self {
        ctx.data(|data| data.get_temp::<Self>(egui::Id::new("active-palette")))
            .unwrap_or_else(|| {
                Self::new(Appearance {
                    dark: ctx.style().visuals.dark_mode,
                    ..Appearance::default()
                })
            })
    }

    pub fn shadow(self) -> egui::epaint::Shadow {
        let (offset, blur, alpha) = match self.theme {
            Theme::InkLemon => (egui::vec2(4.0, 4.0), 0.0, 160),
            Theme::CandyCloud => (egui::vec2(0.0, 5.0), 16.0, 45),
            _ => return egui::epaint::Shadow::NONE,
        };
        egui::epaint::Shadow {
            offset,
            blur,
            spread: 0.0,
            color: Color32::from_black_alpha(alpha),
        }
    }

    pub fn frame(self) -> egui::Frame {
        egui::Frame::none()
            .fill(self.surface)
            .rounding(self.theme.radius())
            .stroke(egui::Stroke::new(self.theme.stroke_width(), self.border))
            .shadow(self.shadow())
    }

    pub fn canvas(self, ui: &egui::Ui) {
        if self.theme == Theme::Blueprint {
            let rect = ui.max_rect();
            let line = Color32::from_rgba_unmultiplied(
                self.border.r(),
                self.border.g(),
                self.border.b(),
                30,
            );
            for x in (rect.left() as i32..rect.right() as i32).step_by(22) {
                ui.painter().line_segment(
                    [
                        egui::pos2(x as f32, rect.top()),
                        egui::pos2(x as f32, rect.bottom()),
                    ],
                    egui::Stroke::new(1.0_f32, line),
                );
            }
            for y in (rect.top() as i32..rect.bottom() as i32).step_by(22) {
                ui.painter().line_segment(
                    [
                        egui::pos2(rect.left(), y as f32),
                        egui::pos2(rect.right(), y as f32),
                    ],
                    egui::Stroke::new(1.0_f32, line),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_themes_are_readable_in_both_appearances() {
        for (theme, dark) in Theme::ALL
            .into_iter()
            .flat_map(|theme| [true, false].map(|dark| (theme, dark)))
        {
            let colors = Palette::new(Appearance { theme, dark });
            for background in [colors.background, colors.surface] {
                for text in [
                    colors.foreground,
                    colors.secondary,
                    colors.muted,
                    colors.accent,
                    colors.success,
                    colors.brand,
                    colors.danger,
                ] {
                    assert!(
                        contrast(text, background) >= 4.5,
                        "Unreadable {theme:?} text in dark={dark}"
                    );
                }
            }
            assert!(contrast(colors.control_border, colors.surface) >= 3.0);
            assert!(contrast(colors.foreground, colors.warm) >= 4.5);
            assert!(contrast(colors.secondary, colors.warm) >= 4.5);
            assert!(contrast(colors.accent, colors.warm) >= 3.0);
            assert!(contrast(colors.action_on, colors.action) >= 4.5);
        }
    }

    #[test]
    fn appearance_round_trips_and_reads_legacy_modes() {
        for theme in Theme::ALL {
            for dark in [true, false] {
                let appearance = Appearance { theme, dark };
                let encoded = serde_json::to_string(&appearance).unwrap();
                assert_eq!(Appearance::parse(&encoded), appearance);
                assert!(encoded.contains(theme.id()));
            }
        }
        assert!(!Appearance::parse("light\n").dark);
        assert!(Appearance::parse("dark").dark);
        assert_eq!(Appearance::parse("{broken"), Appearance::default());
        assert_eq!(
            Appearance::parse("{\"theme\":\"missing\"}"),
            Appearance::default()
        );
    }

    #[test]
    fn retired_theme_falls_back_without_changing_mode() {
        for dark in [true, false] {
            let value = serde_json::json!({"theme": "arcade-cabinet", "dark": dark});
            let appearance = Appearance::parse(&value.to_string());
            assert_eq!(
                appearance,
                Appearance {
                    theme: Theme::InkLemon,
                    dark
                }
            );
            assert_eq!(
                serde_json::to_value(appearance).unwrap()["theme"],
                "ink-lemon"
            );
        }
    }
}
