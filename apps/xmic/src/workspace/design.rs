//! Shared layout, typography and color tokens for the XMic workspace.
use gpui::{BoxShadow, point, px, rgba};

pub const UI_FONT: &str = "Segoe UI Variable Text";
pub const MONO_FONT: &str = "Cascadia Mono";
const CJK_HEADING_FONT: &str = "Microsoft YaHei";

pub fn heading_font(text: &str) -> &'static str {
    // Keep mixed-script headings on the UI font for consistent Latin metrics.
    if !text.is_empty()
        && text
            .chars()
            .all(|ch| ('\u{3400}'..='\u{9fff}').contains(&ch))
    {
        CJK_HEADING_FONT
    } else {
        UI_FONT
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ShellLayout {
    pub short: bool,
    pub page_padding: f32,
    pub page_top: f32,
    pub content_width: f32,
}

impl ShellLayout {
    pub fn new(width: f32, height: f32) -> Self {
        let page_padding = if width < 900. { 16. } else { 26. };
        Self {
            short: height <= 640.,
            page_padding,
            page_top: if height <= 640. { 14. } else { 22. },
            content_width: (width - page_padding * 2.).clamp(0., 1180.),
        }
    }
    pub fn narrow_content(self) -> bool {
        self.content_width <= 740.
    }
    pub fn medium_content(self) -> bool {
        self.content_width <= 930.
    }
    pub fn editor_width(self) -> f32 {
        if self.medium_content() {
            self.content_width
        } else {
            self.content_width - 248.
        }
    }
}

#[derive(Clone, Copy)]
pub enum NoticeTone {
    Danger,
    Warning,
    Success,
    Info,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg: u32,
    pub chrome: u32,
    pub surface: u32,
    pub raised: u32,
    pub strong: u32,
    pub line: u32,
    pub line_strong: u32,
    pub text: u32,
    pub secondary: u32,
    pub muted: u32,
    pub accent: u32,
    pub accent_strong: u32,
    pub accent_ink: u32,
    pub accent_border: u32,
    pub switch_on: u32,
    pub cyan: u32,
    pub amber: u32,
    pub danger: u32,
    pub danger_button_border: u32,
    pub danger_button_text: u32,
    pub danger_button_surface: u32,
    pub danger_button_hover_border: u32,
    pub danger_button_hover_text: u32,
    pub danger_button_hover_surface: u32,
    pub popover: u32,
    pub nav_active_bg: u32,
    pub switch_off: u32,
}
impl Palette {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                bg: 0x111219,
                chrome: 0x191a24,
                surface: 0x1d1f2b,
                raised: 0x242635,
                strong: 0x303346,
                line: 0x303243,
                line_strong: 0x44475c,
                text: 0xf5f5fc,
                secondary: 0xd5d6e9,
                muted: 0xa0a3bc,
                accent: 0xb2a4ff,
                accent_strong: 0xc3baff,
                accent_ink: 0x1d1543,
                accent_border: 0x7766cb,
                switch_on: 0x8471f5,
                switch_off: 0x50536a,
                cyan: 0x55dfc4,
                amber: 0xffbf69,
                danger: 0xf87171,
                danger_button_border: 0x9f4d47,
                danger_button_text: 0xffe1de,
                danger_button_surface: 0x3a1c1a,
                danger_button_hover_border: 0xc96058,
                danger_button_hover_text: 0xffffff,
                danger_button_hover_surface: 0x47211e,
                popover: 0x292b3c,
                nav_active_bg: 0xa18aff24,
            }
        } else {
            Self {
                dark,
                bg: 0xf4f5fa,
                chrome: 0xffffff,
                surface: 0xffffff,
                raised: 0xf8f9fc,
                strong: 0xe9ebf5,
                line: 0xe4e6f0,
                line_strong: 0xced2e1,
                text: 0x1d2037,
                secondary: 0x3f455f,
                muted: 0x69708b,
                accent: 0x624cde,
                accent_strong: 0x523cc5,
                accent_ink: 0xffffff,
                accent_border: 0xa99df4,
                switch_on: 0x6954ea,
                switch_off: 0xa5abc0,
                cyan: 0x007f71,
                amber: 0xac6212,
                danger: 0xdc2626,
                danger_button_border: 0xf87171,
                danger_button_text: 0x991b1b,
                danger_button_surface: 0xfee2e2,
                danger_button_hover_border: 0xef4444,
                danger_button_hover_text: 0x7f1d1d,
                danger_button_hover_surface: 0xfecaca,
                popover: 0xffffff,
                nav_active_bg: 0x6d52ff19,
            }
        }
    }
    pub fn notice_colors(self, tone: NoticeTone) -> (u32, u32, u32, u32) {
        match (self.dark, tone) {
            (true, NoticeTone::Danger) => (0x2d161b, 0x763934, 0xffc8c3, 0xe8aaa5),
            (false, NoticeTone::Danger) => (0xfef2f2, 0xfca5a5, 0x991b1b, 0xb91c1c),
            (true, NoticeTone::Warning) => (0x2b2114, 0x705829, 0xf4d59a, 0xd2ba91),
            (false, NoticeTone::Warning) => (0xfffbeb, 0xfcd34d, 0x92400e, 0xb45309),
            (true, NoticeTone::Success) => (0x101d1b, 0x264440, 0xb9ebe7, 0x83b9b5),
            (false, NoticeTone::Success) => (0xecfdf5, 0x6ee7b7, 0x065f46, 0x047857),
            (true, NoticeTone::Info) => (0x122321, 0x315a57, 0xb9ebe7, 0x91c6c2),
            (false, NoticeTone::Info) => (0xf0f9ff, 0x7dd3fc, 0x075985, 0x0369a1),
        }
    }
    pub fn surface_shadow(self) -> BoxShadow {
        BoxShadow {
            color: rgba(if self.dark { 0x08061228 } else { 0x23205e0a }).into(),
            offset: point(px(0.), px(3.)),
            blur_radius: px(12.),
            spread_radius: px(0.),
        }
    }
    pub fn popover_shadow(self) -> BoxShadow {
        BoxShadow {
            color: rgba(if self.dark { 0x0000006b } else { 0x0f172a24 }).into(),
            offset: point(px(0.), px(if self.dark { 10. } else { 8. })),
            blur_radius: px(24.),
            spread_radius: px(0.),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_font_preserves_latin_and_mixed_script_titles() {
        assert_eq!(heading_font("实时声音监控"), "Microsoft YaHei");
        assert_eq!(heading_font("Live audio monitor"), UI_FONT);
        assert_eq!(heading_font("关于 XMic"), UI_FONT);
        assert_eq!(heading_font(""), UI_FONT);
    }

    #[test]
    fn workspace_fills_small_windows_and_caps_wide_layouts() {
        let small = ShellLayout::new(720., 520.);
        assert_eq!(small.content_width, 688.);
        assert_eq!(small.editor_width(), small.content_width);
        assert!(small.short && small.narrow_content());
        let desktop = ShellLayout::new(1120., 760.);
        assert_eq!(desktop.content_width, 1068.);
        assert_eq!(desktop.editor_width(), 820.);
        assert!(!desktop.medium_content());
        assert_eq!(ShellLayout::new(1920., 1080.).content_width, 1180.);
    }
}
