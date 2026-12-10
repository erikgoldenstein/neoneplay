use gpui::{Animation, Hsla, Rgba, ease_out_quint, rgb, rgba};
use std::time::Duration;

/// Global 200ms transition duration used across all UI animations.
pub const TRANSITION_DURATION: Duration = Duration::from_millis(200);

/// Standard 200ms ease-out GPUI animation.
pub fn transition_200ms() -> Animation {
    Animation::new(TRANSITION_DURATION).with_easing(ease_out_quint())
}

/// Modern shadcn/Linear-inspired Zinc + Violet palette (preserving the Slate/Violet identity).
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
    pub modal_bg: Rgba,
    pub modal_section_bg: Rgba,
    pub modal_inner_bg: Rgba,
    pub input_bg: Rgba,
    pub input_border: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub accent: Rgba,
    pub accent_hover: Rgba,
    pub accent_soft: Rgba,
    pub danger: Rgba,
    pub success: Rgba,
    pub warning: Rgba,
    pub edge_stroke: Rgba,
    pub edge_label_bg: Rgba,
}

impl Theme {
    pub fn light() -> Self {
        Self {
            dark: false,
            canvas_bg: rgb(0xfafafa),          // zinc-50 crisp canvas
            dot_color: rgba(0x94a3b855),       // subtle cool-slate dots
            header_bg: rgba(0xfffffff2),       // translucent pure white header
            pill_bg: rgb(0xf4f4f5),            // zinc-100 muted pill surface
            card_bg: rgba(0xfffffff8),         // pure elevated white card
            card_header_bg: rgb(0xfafafa),     // subtle zinc-50 card header
            card_error_bg: rgb(0xfff1f2),      // rose-50
            card_border: rgb(0xe4e4e7),        // zinc-200 hairline border
            modal_bg: rgb(0xffffff),           // crisp white shadcn dialog
            modal_section_bg: rgb(0xfafafa),   // zinc-50
            modal_inner_bg: rgb(0xf4f4f5),     // zinc-100
            input_bg: rgb(0xffffff),           // white input
            input_border: rgb(0xd4d4d8),       // zinc-300
            text_primary: rgb(0x09090b),       // zinc-950 deep ink
            text_secondary: rgb(0x3f3f46),     // zinc-700
            text_muted: rgb(0x71717a),         // zinc-500
            accent: rgb(0x7c3aed),             // violet-600 modern primary
            accent_hover: rgb(0x6d28d9),       // violet-700
            accent_soft: rgb(0xede9fe),        // violet-100
            danger: rgb(0xe11d48),             // rose-600
            success: rgb(0x059669),            // emerald-600
            warning: rgb(0xd97706),            // amber-600
            edge_stroke: rgb(0x6366f1),        // indigo-500 crisp edges
            edge_label_bg: rgba(0x18181bcc),   // zinc-900/80 pill
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            canvas_bg: rgb(0x09090b),          // zinc-950 deep obsidian canvas
            dot_color: rgba(0x3f3f4680),       // zinc-700/50 subtle dots
            header_bg: rgba(0x111114f2),       // obsidian translucent header
            pill_bg: rgb(0x18181b),            // zinc-900 muted pill
            card_bg: rgba(0x141418f8),         // elevated dark card
            card_header_bg: rgb(0x18181b),     // zinc-900 card header
            card_error_bg: rgb(0x4c0519),      // rose-950
            card_border: rgb(0x27272a),        // zinc-800 hairline border
            modal_bg: rgb(0x111114),           // deep shadcn dark dialog
            modal_section_bg: rgb(0x18181b),   // zinc-900
            modal_inner_bg: rgb(0x27272a),     // zinc-800
            input_bg: rgb(0x09090b),           // zinc-950 recessed input
            input_border: rgb(0x3f3f46),       // zinc-700
            text_primary: rgb(0xfafafa),       // zinc-50 crisp white
            text_secondary: rgb(0xd4d4d8),     // zinc-300
            text_muted: rgb(0x71717a),         // zinc-500
            accent: rgb(0x8b5cf6),             // violet-500 luminous dark accent
            accent_hover: rgb(0x7c3aed),       // violet-600
            accent_soft: rgb(0x2e1065),        // violet-950
            danger: rgb(0xf43f5e),             // rose-500
            success: rgb(0x10b981),            // emerald-500
            warning: rgb(0xf59e0b),            // amber-500
            edge_stroke: rgb(0x818cf8),        // indigo-400 luminous edges
            edge_label_bg: rgba(0x27272ae6),   // zinc-800/90 pill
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
