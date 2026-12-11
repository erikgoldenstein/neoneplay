use gpui::{Animation, Hsla, Rgba, ease_in_out, ease_out_quint, rgb, rgba};
use std::time::Duration;

/// Global 200ms transition duration used across all UI animations.
pub const TRANSITION_DURATION: Duration = Duration::from_millis(200);

/// Smooth 240ms transition duration for color and toggle state changes.
pub const TOGGLE_TRANSITION_DURATION: Duration = Duration::from_millis(240);

/// Standard 200ms ease-out GPUI animation.
pub fn transition_200ms() -> Animation {
    Animation::new(TRANSITION_DURATION).with_easing(ease_out_quint())
}

/// Smooth 240ms ease-in-out animation for switches, pills, and color morphs.
pub fn transition_smooth_240ms() -> Animation {
    Animation::new(TOGGLE_TRANSITION_DURATION).with_easing(ease_in_out)
}

/// Linearly interpolate two `Rgba` colors for smooth 200ms color transitions.
pub fn lerp_rgba(from: Rgba, to: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    Rgba {
        r: from.r + (to.r - from.r) * t,
        g: from.g + (to.g - from.g) * t,
        b: from.b + (to.b - from.b) * t,
        a: from.a + (to.a - from.a) * t,
    }
}

/// Refactoring UI WCAG-verified Zinc + Violet design token system (Light & Dark).
/// - Strictly 3 text hierarchy stops (`text_primary`, `text_secondary`, `text_muted`), all >= 4.5:1 WCAG AA.
/// - Dedicated semantic badge foreground/background ramps (never grey on color, never low-contrast dark-on-dark).
/// - Light-from-above surface elevation (`surface_top_highlight`).
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub canvas_bg: Rgba,
    pub dot_color: Rgba,
    pub header_bg: Rgba,
    pub pill_bg: Rgba,
    pub card_bg: Rgba,
    pub card_header_bg: Rgba,
    pub card_error_bg: Rgba,
    pub card_border: Rgba,
    pub surface_top_highlight: Rgba,
    pub modal_bg: Rgba,
    pub modal_section_bg: Rgba,
    pub modal_inner_bg: Rgba,
    pub input_bg: Rgba,
    pub input_border: Rgba,
    // 3 text hierarchy colors (§2.2.a) — all >= 4.5:1 against their surfaces (§5.6)
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    // Primary violet ramp
    pub accent: Rgba,
    pub accent_hover: Rgba,
    pub accent_soft: Rgba,
    pub accent_text: Rgba,
    pub accent_border: Rgba,
    // Semantic ramps (solid + tinted badge bg + high-contrast badge text)
    pub danger: Rgba,
    pub danger_soft: Rgba,
    pub danger_text: Rgba,
    pub success: Rgba,
    pub success_soft: Rgba,
    pub success_text: Rgba,
    pub warning: Rgba,
    pub warning_soft: Rgba,
    pub warning_text: Rgba,
    // Graph edges
    pub edge_stroke: Rgba,
    pub edge_label_bg: Rgba,
}

impl Theme {
    pub fn light() -> Self {
        Self {
            dark: false,
            canvas_bg: rgb(0xfafafa),            // zinc-50
            dot_color: rgba(0x94a3b855),         // subtle cool-slate dots
            header_bg: rgba(0xfffffff5),         // pure white translucent header
            pill_bg: rgb(0xf4f4f5),              // zinc-100 muted surface
            card_bg: rgb(0xffffff),              // pure elevated white
            card_header_bg: rgb(0xfafafa),       // zinc-50
            card_error_bg: rgb(0xfff1f2),        // rose-50
            card_border: rgb(0xe4e4e7),          // zinc-200 hairline
            surface_top_highlight: rgb(0xffffff),
            modal_bg: rgb(0xffffff),             // crisp white dialog
            modal_section_bg: rgb(0xfafafa),     // zinc-50
            modal_inner_bg: rgb(0xf4f4f5),       // zinc-100
            input_bg: rgb(0xffffff),             // white input
            input_border: rgb(0xd4d4d8),         // zinc-300
            text_primary: rgb(0x09090b),         // zinc-950 (~19:1 on white)
            text_secondary: rgb(0x3f3f46),       // zinc-700 (~9.7:1 on white)
            text_muted: rgb(0x52525b),           // zinc-600 (~6.8:1 on zinc-100, WCAG AA+)
            accent: rgb(0x7c3aed),               // violet-600 (~5.7:1 with white)
            accent_hover: rgb(0x6d28d9),         // violet-700
            accent_soft: rgb(0xf5f3ff),          // violet-50
            accent_text: rgb(0x6d28d9),          // violet-700 (~6.9:1 on violet-50)
            accent_border: rgb(0xddd6fe),        // violet-200
            danger: rgb(0xe11d48),               // rose-600
            danger_soft: rgb(0xfff1f2),          // rose-50
            danger_text: rgb(0xbe123c),          // rose-700 (~6.3:1 on rose-50)
            success: rgb(0x059669),              // emerald-600
            success_soft: rgb(0xecfdf5),         // emerald-50
            success_text: rgb(0x047857),         // emerald-700 (~5.3:1 on emerald-50)
            warning: rgb(0xd97706),              // amber-600
            warning_soft: rgb(0xfffbeb),         // amber-50
            warning_text: rgb(0xb45309),         // amber-700 (~5.0:1 on amber-50)
            edge_stroke: rgb(0x6366f1),          // indigo-500
            edge_label_bg: rgba(0x18181bd9),     // zinc-900/85
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            canvas_bg: rgb(0x09090b),            // zinc-950 deep obsidian
            dot_color: rgba(0x3f3f467a),         // subtle zinc-700 dots
            header_bg: rgba(0x111114f5),         // obsidian header
            pill_bg: rgb(0x18181b),              // zinc-900 muted surface
            card_bg: rgb(0x141418),              // elevated dark card
            card_header_bg: rgb(0x18181b),       // zinc-900
            card_error_bg: rgb(0x4c0519),        // rose-950
            card_border: rgb(0x27272a),          // zinc-800 hairline
            surface_top_highlight: rgb(0x3f3f46), // subtle top-edge light (§6.1.2)
            modal_bg: rgb(0x111114),             // deep dialog surface
            modal_section_bg: rgb(0x18181b),     // zinc-900
            modal_inner_bg: rgb(0x27272a),       // zinc-800
            input_bg: rgb(0x09090b),             // zinc-950 inset well (§6.1.3)
            input_border: rgb(0x3f3f46),         // zinc-700
            text_primary: rgb(0xfafafa),         // zinc-50 (~17:1 on #141418)
            text_secondary: rgb(0xd4d4d8),       // zinc-300 (~12:1)
            text_muted: rgb(0xa1a1aa),           // zinc-400 (~7.1:1 on #18181b, WCAG AA+)
            accent: rgb(0x7c3aed),               // violet-600 (~5.7:1 with white text)
            accent_hover: rgb(0x8b5cf6),         // violet-500 brighter on hover in dark mode
            accent_soft: rgb(0x2e1065),          // violet-950
            accent_text: rgb(0xc4b5fd),          // violet-300 (~8.4:1 on violet-950)
            accent_border: rgb(0x5b21b6),        // violet-800
            danger: rgb(0xe11d48),               // rose-600
            danger_soft: rgb(0x4c0519),          // rose-950
            danger_text: rgb(0xfda4af),          // rose-300 (~8.1:1 on rose-950)
            success: rgb(0x059669),              // emerald-600
            success_soft: rgb(0x022c22),         // emerald-950
            success_text: rgb(0x6ee7b7),         // emerald-300 (~10.8:1 on emerald-950)
            warning: rgb(0xd97706),              // amber-600
            warning_soft: rgb(0x451a03),         // amber-950
            warning_text: rgb(0xfcd34d),         // amber-300 (~11.4:1 on amber-950)
            edge_stroke: rgb(0x818cf8),          // indigo-400
            edge_label_bg: rgba(0x27272ae6),     // zinc-800/90
        }
    }

    pub fn for_mode(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }
}

/// Parse a `#RRGGBB` hex string into a GPUI `Rgba` color (fallback modern violet).
pub fn parse_hex_color(hex: &str) -> Rgba {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6 {
        if let Ok(val) = u32::from_str_radix(clean, 16) {
            return rgb(val);
        }
    }
    rgb(0x7c3aed)
}

pub fn hsla_from_hex(hex: &str) -> Hsla {
    parse_hex_color(hex).into()
}
