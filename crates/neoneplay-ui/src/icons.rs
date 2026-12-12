use gpui::{Hsla, Styled, Svg, px, rems, svg};

/// Crisp, Lucide-style monochrome SVG icons rendered natively via GPUI's `resvg`/`usvg`
/// pipeline (works identically on Desktop and Web/WASM with zero missing-font tofu squares).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Plus,
    Minus,
    History,
    Settings,
    Sun,
    Moon,
    Refresh,
    Close,
    Check,
    ChevronDown,
    ChevronUp,
    ArrowUpRight,
    Pencil,
    Bell,
    CornerDownLeft,
    ArrowUpDown,
}

impl Icon {
    pub const ALL: [Self; 16] = [
        Self::Plus,
        Self::Minus,
        Self::History,
        Self::Settings,
        Self::Sun,
        Self::Moon,
        Self::Refresh,
        Self::Close,
        Self::Check,
        Self::ChevronDown,
        Self::ChevronUp,
        Self::ArrowUpRight,
        Self::Pencil,
        Self::Bell,
        Self::CornerDownLeft,
        Self::ArrowUpDown,
    ];

    pub const fn svg_bytes(self) -> &'static [u8] {
        match self {
            Self::Plus => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/><path d="M12 5v14"/></svg>"##,
            Self::Minus => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/></svg>"##,
            Self::History => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/><path d="M12 7v5l4 2"/></svg>"##,
            Self::Settings => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/></svg>"##,
            Self::Sun => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><path d="M12 2v2"/><path d="M12 20v2"/><path d="m4.93 4.93 1.41 1.41"/><path d="m17.66 17.66 1.41 1.41"/><path d="M2 12h2"/><path d="M20 12h2"/><path d="m6.34 17.66-1.41 1.41"/><path d="m19.07 4.93-1.41 1.41"/></svg>"##,
            Self::Moon => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/></svg>"##,
            Self::Refresh => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 1 1-2.64-6.36L21 8"/><path d="M21 3v5h-5"/></svg>"##,
            Self::Close => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg>"##,
            Self::Check => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5"/></svg>"##,
            Self::ChevronDown => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6"/></svg>"##,
            Self::ChevronUp => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m18 15-6-6-6 6"/></svg>"##,
            Self::ArrowUpRight => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M7 7h10v10"/><path d="M7 17 17 7"/></svg>"##,
            Self::Pencil => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/><path d="m15 5 4 4"/></svg>"##,
            Self::Bell => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10.268 21a2 2 0 0 0 3.464 0"/><path d="M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326"/></svg>"##,
            Self::CornerDownLeft => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 10 4 15 9 20"/><path d="M20 4v7a4 4 0 0 1-4 4H4"/></svg>"##,
            Self::ArrowUpDown => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="m21 16-4 4-4-4"/><path d="M17 20V4"/><path d="m3 8 4-4 4 4"/><path d="M7 4v16"/></svg>"##,
        }
    }
}

/// Fixed pixel-sized SVG icon (for headers, modals, zoom controls, toasts).
#[inline]
pub fn icon_px(icon: Icon, size_px: f32, color: impl Into<Hsla>) -> Svg {
    svg()
        .data(icon.svg_bytes())
        .size(px(size_px))
        .flex_shrink_0()
        .text_color(color)
}

/// Zoom-proportional SVG icon sized in `rems` (for elements inside `RemSizeScope` cards).
#[inline]
pub fn icon_rem(icon: Icon, size_at_1x: f32, color: impl Into<Hsla>) -> Svg {
    svg()
        .data(icon.svg_bytes())
        .size(rems(size_at_1x / 16.0))
        .flex_shrink_0()
        .text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pure-Rust OpenType `cmap` format-4 lookup to verify a Unicode BMP code point exists in a TTF font.
    fn ttf_has_codepoint(ttf: &[u8], cp: u32) -> bool {
        if ttf.len() < 12 || cp > 0xFFFF {
            return false;
        }
        let num_tables = u16::from_be_bytes([ttf[4], ttf[5]]) as usize;
        let mut cmap_off = None;
        for i in 0..num_tables {
            let rec = 12 + i * 16;
            if rec + 16 > ttf.len() {
                break;
            }
            if &ttf[rec..rec + 4] == b"cmap" {
                cmap_off = Some(u32::from_be_bytes([
                    ttf[rec + 8],
                    ttf[rec + 9],
                    ttf[rec + 10],
                    ttf[rec + 11],
                ]) as usize);
                break;
            }
        }
        let Some(cmap) = cmap_off else {
            return false;
        };
        if cmap + 4 > ttf.len() {
            return false;
        }
        let subtables = u16::from_be_bytes([ttf[cmap + 2], ttf[cmap + 3]]) as usize;
        for i in 0..subtables {
            let rec = cmap + 4 + i * 8;
            if rec + 8 > ttf.len() {
                break;
            }
            let sub_off = cmap
                + u32::from_be_bytes([ttf[rec + 4], ttf[rec + 5], ttf[rec + 6], ttf[rec + 7]])
                    as usize;
            if sub_off + 14 > ttf.len() {
                continue;
            }
            let format = u16::from_be_bytes([ttf[sub_off], ttf[sub_off + 1]]);
            if format != 4 {
                continue;
            }
            let seg_count = (u16::from_be_bytes([ttf[sub_off + 6], ttf[sub_off + 7]]) / 2) as usize;
            let end_codes_off = sub_off + 14;
            let start_codes_off = end_codes_off + seg_count * 2 + 2;
            let id_delta_off = start_codes_off + seg_count * 2;
            let id_range_off = id_delta_off + seg_count * 2;
            let c = cp as u16;
            for s in 0..seg_count {
                let end = u16::from_be_bytes([
                    ttf[end_codes_off + s * 2],
                    ttf[end_codes_off + s * 2 + 1],
                ]);
                let start = u16::from_be_bytes([
                    ttf[start_codes_off + s * 2],
                    ttf[start_codes_off + s * 2 + 1],
                ]);
                if c >= start && c <= end {
                    let range_offset = u16::from_be_bytes([
                        ttf[id_range_off + s * 2],
                        ttf[id_range_off + s * 2 + 1],
                    ]);
                    let glyph_id = if range_offset == 0 {
                        let delta = i16::from_be_bytes([
                            ttf[id_delta_off + s * 2],
                            ttf[id_delta_off + s * 2 + 1],
                        ]);
                        (c as i32 + delta as i32) as u16
                    } else {
                        let glyph_addr = id_range_off
                            + s * 2
                            + range_offset as usize
                            + ((c - start) as usize) * 2;
                        if glyph_addr + 2 > ttf.len() {
                            0
                        } else {
                            u16::from_be_bytes([ttf[glyph_addr], ttf[glyph_addr + 1]])
                        }
                    };
                    if glyph_id != 0 {
                        return true;
                    }
                }
            }
        }
        false
    }

    #[test]
    fn all_svg_icons_are_valid_svg_markup() {
        for ic in Icon::ALL {
            let s = std::str::from_utf8(ic.svg_bytes()).expect("valid utf-8");
            assert!(s.starts_with("<svg "), "{ic:?} must start with <svg");
            assert!(s.ends_with("</svg>"), "{ic:?} must end with </svg>");
            assert!(s.contains("viewBox=\"0 0 24 24\""), "{ic:?} viewBox");
        }
    }

    #[test]
    fn bundled_fonts_contain_every_ui_unicode_glyph() {
        let fonts: &[(&str, &[u8])] = &[
            ("Regular", include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf")),
            ("Medium", include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf")),
            ("SemiBold", include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf")),
            ("Bold", include_bytes!("../assets/fonts/IBMPlexSans-Bold.ttf")),
        ];
        // Every non-ASCII character rendered as UI text (all icon-like glyphs must use `Icon` SVGs!)
        let ui_chars = ['·', 'Δ', '–', '—', '•', '…', '→'];
        for (weight, bytes) in fonts {
            for ch in ui_chars {
                assert!(
                    ttf_has_codepoint(bytes, ch as u32),
                    "Bundled IBM Plex Sans {weight} is missing UI glyph '{ch}' (U+{:04X})!",
                    ch as u32
                );
            }
        }
    }
}
