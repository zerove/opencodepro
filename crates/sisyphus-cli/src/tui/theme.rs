// ── OpenCode 风格主题 ───────────────────────────────
// 参考：opencode 的 internal/tui/theme/opencode.go
// 使用柔和、干净的配色，视觉噪音最小化。

use ratatui::style::Color;

/// 主题模式：深色或浅色。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ThemeMode {
    Dark,
    Light,
}

/// TUI 的语义色集合。
/// 部分字段预留给未来的渲染特性（滚动条、状态行等）。
#[derive(Debug, Clone)]
#[expect(dead_code)]
pub struct Theme {
    pub mode: ThemeMode,
    // 表面色
    pub bg: Color,
    pub bg_secondary: Color,
    pub bg_darker: Color,
    pub fg: Color,
    pub muted: Color,
    pub selection: Color,
    pub border: Color,
    // 语义色
    pub primary: Color,   // Brand accent
    pub secondary: Color, // Secondary accent
    pub accent: Color,    // Tertiary accent
    pub error: Color,
    pub warning: Color,
    pub success: Color,
    pub info: Color,
    pub emphasized: Color,
    // 派生辅助
    pub status_bg: Color,
    pub status_fg: Color,
    pub scrollbar: Color,
}

impl Theme {
    /// Dark (Stitch AI Theme: Deep Obsidian & Neon Cyan).
    pub fn dark() -> Self {
        Self {
            mode: ThemeMode::Dark,
            bg: Color::Rgb(0x0a, 0x0e, 0x17), // Deep Obsidian
            bg_secondary: Color::Rgb(0x0f, 0x16, 0x26), // Card surface
            bg_darker: Color::Rgb(0x05, 0x07, 0x0b), // Terminal dark
            fg: Color::Rgb(0xec, 0xf0, 0xf1), // Clean white
            muted: Color::Rgb(0x7f, 0x8c, 0x8d), // Muted gray
            selection: Color::Rgb(0x16, 0x20, 0x35), // Selection highlight
            border: Color::Rgb(0x00, 0xf0, 0xff), // Neon Cyan border
            primary: Color::Rgb(0x00, 0xf0, 0xff), // Neon Cyan primary accent
            secondary: Color::Rgb(0x70, 0x00, 0xff), // Neural Purple secondary
            accent: Color::Rgb(0x00, 0xff, 0x66), // Success Neon Green accent
            error: Color::Rgb(0xff, 0x55, 0x55), // Red error
            warning: Color::Rgb(0xff, 0xb8, 0x00), // Amber warning
            success: Color::Rgb(0x00, 0xff, 0x66), // Green success
            info: Color::Rgb(0x00, 0xf0, 0xff), // Cyan info
            emphasized: Color::Rgb(0xff, 0xd7, 0x00), // Gold emphasized
            status_bg: Color::Rgb(0x05, 0x07, 0x0b),
            status_fg: Color::Rgb(0x00, 0xf0, 0xff),
            scrollbar: Color::Rgb(0x16, 0x20, 0x35),
        }
    }

    /// Light.
    pub fn light() -> Self {
        Self {
            mode: ThemeMode::Light,
            bg: Color::Rgb(0xf5, 0xf5, 0xf5),
            bg_secondary: Color::Rgb(0xee, 0xee, 0xee),
            bg_darker: Color::Rgb(0xff, 0xff, 0xff),
            fg: Color::Rgb(0x33, 0x33, 0x33),
            muted: Color::Rgb(0x88, 0x88, 0x88),
            selection: Color::Rgb(0xe0, 0xe0, 0xe0),
            border: Color::Rgb(0xcc, 0xcc, 0xcc),
            primary: Color::Rgb(0x40, 0x80, 0xd0),    // Blue
            secondary: Color::Rgb(0x70, 0x50, 0xb0),  // Purple
            accent: Color::Rgb(0xc0, 0x80, 0x30),     // Gold
            error: Color::Rgb(0xc0, 0x40, 0x40),      // Red
            warning: Color::Rgb(0xc0, 0x80, 0x30),    // Orange
            success: Color::Rgb(0x40, 0x90, 0x50),    // Green
            info: Color::Rgb(0x30, 0x80, 0x88),       // Cyan
            emphasized: Color::Rgb(0xa0, 0x80, 0x20), // Yellow
            status_bg: Color::Rgb(0xff, 0xff, 0xff),
            status_fg: Color::Rgb(0x88, 0x88, 0x88),
            scrollbar: Color::Rgb(0xcc, 0xcc, 0xcc),
        }
    }
}
