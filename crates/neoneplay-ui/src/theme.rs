use gpui::{Hsla, Rgba, rgb, rgba};

/// 1-to-1 color palette derived from the original NE:ONE Play Tailwind Slate + Violet theme.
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
            canvas_bg: rgb(0xf8fafc),       // slate-50
            dot_color: rgba(0x00000044),    // black dots
            header_bg: rgb(0xf8fafc),       // slate-50
            pill_bg: rgb(0xf1f5f9),         // slate-100
            card_bg: rgba(0xffffffeb),      // white/[0.92]
            card_header_bg: rgba(0xf8fafceb), // slate-50/[0.92]
            card_error_bg: rgb(0xfee2e2),   // red-100
            card_border: rgb(0xe2e8f0),     // slate-200
            modal_bg: rgb(0xf1f5f9),        // slate-100
            modal_section_bg: rgb(0xe2e8f0), // slate-200
            modal_inner_bg: rgb(0xcbd5e1),  // slate-300
            input_bg: rgb(0xffffff),        // white
            input_border: rgb(0x94a3b8),    // slate-400
            text_primary: rgb(0x1e293b),    // slate-800
            text_secondary: rgb(0x475569),  // slate-600
            text_muted: rgb(0x64748b),      // slate-500
            accent: rgb(0xa78bfa),          // violet-400
            accent_hover: rgb(0x7c3aed),    // violet-600
            accent_soft: rgb(0xc4b5fd),     // violet-300
            danger: rgb(0xef4444),          // red-500
            success: rgb(0x22c55e),         // green-500
            warning: rgb(0xf59e0b),         // amber-500
            edge_stroke: rgb(0x475569),     // slate-600
            edge_label_bg: rgba(0xa9a9a999),
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            canvas_bg: rgb(0x475569),       // slate-600 (1-to-1 with original Canvas.js)
            dot_color: rgba(0x00000066),
            header_bg: rgb(0x334155),       // slate-700
            pill_bg: rgb(0x1e293b),         // slate-800
            card_bg: rgba(0x1e293bf0),      // slate-800/[0.94]
            card_header_bg: rgba(0x334155f0), // slate-700/[0.94]
            card_error_bg: rgb(0x7f1d1d),   // red-900
            card_border: rgb(0x475569),     // slate-600
            modal_bg: rgb(0x1e293b),        // slate-800
            modal_section_bg: rgb(0x334155), // slate-700
            modal_inner_bg: rgb(0x475569),  // slate-600
            input_bg: rgb(0x0f172a),        // slate-900
            input_border: rgb(0x64748b),    // slate-500
            text_primary: rgb(0xf8fafc),    // slate-50
            text_secondary: rgb(0xe2e8f0),  // slate-200
            text_muted: rgb(0x94a3b8),      // slate-400
            accent: rgb(0x8b5cf6),          // violet-500
            accent_hover: rgb(0x7c3aed),    // violet-600
            accent_soft: rgb(0x6d28d9),     // violet-700
            danger: rgb(0xef4444),          // red-500
            success: rgb(0x22c55e),         // green-500
            warning: rgb(0xf59e0b),         // amber-500
            edge_stroke: rgb(0xe2e8f0),     // slate-200
            edge_label_bg: rgba(0x1e293bcc),
        }
    }

    pub fn for_mode(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }
}

/// Parse a `#RRGGBB` hex string into a GPUI `Rgba` color (fallback white).
pub fn parse_hex_color(hex: &str) -> Rgba {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6 {
        if let Ok(val) = u32::from_str_radix(clean, 16) {
            return rgb(val);
        }
    }
    rgb(0xa78bfa)
}

pub fn hsla_from_hex(hex: &str) -> Hsla {
    parse_hex_color(hex).into()
}
