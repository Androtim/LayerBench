//! Pure-Rust 8x16 crisp bitmap font, Stress-Lab HUD layout, hit-testing, and RGBA8 renderer.
//! Zero external crates or copyrighted font assets.

use crate::lab::{HudAction, HudItem, LabSettings, SPARKLINE_LEN, TelemetrySnapshot};

/// 8x16 monospace bitmap font for ASCII `32..=126` (95 printable characters).
/// Each row is an 8-bit mask where bit 7 (0x80) is the leftmost pixel.
#[rustfmt::skip]
const FONT_8X16: [[u8; 16]; 95] = [
    // 32 ' '
    [0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00],
    // 33 '!'
    [0x00,0x00,0x18,0x3C,0x3C,0x3C,0x18,0x18,0x18,0x00,0x18,0x18,0x00,0x00,0x00,0x00],
    // 34 '"'
    [0x00,0x66,0x66,0x66,0x24,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00],
    // 35 '#'
    [0x00,0x00,0x36,0x36,0x7F,0x36,0x36,0x36,0x7F,0x36,0x36,0x00,0x00,0x00,0x00,0x00],
    // 36 '$'
    [0x00,0x18,0x3E,0x63,0x60,0x3C,0x06,0x06,0x63,0x3E,0x18,0x00,0x00,0x00,0x00,0x00],
    // 37 '%'
    [0x00,0x00,0x62,0x64,0x08,0x10,0x20,0x4C,0x8C,0x00,0x00,0x00,0x00,0x00,0x00,0x00],
    // 38 '&'
    [0x00,0x00,0x38,0x6C,0x6C,0x38,0x76,0xDC,0xCC,0xCC,0x76,0x00,0x00,0x00,0x00,0x00],
    // 39 '\''
    [0x00,0x18,0x18,0x18,0x30,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00],
    // 40 '('
    [0x00,0x0C,0x18,0x30,0x30,0x60,0x60,0x60,0x30,0x30,0x18,0x0C,0x00,0x00,0x00,0x00],
    // 41 ')'
    [0x00,0x30,0x18,0x0C,0x0C,0x06,0x06,0x06,0x0C,0x0C,0x18,0x30,0x00,0x00,0x00,0x00],
    // 42 '*'
    [0x00,0x00,0x00,0x00,0x66,0x3C,0xFF,0x3C,0x66,0x00,0x00,0x00,0x00,0x00,0x00,0x00],
    // 43 '+'
    [0x00,0x00,0x00,0x00,0x18,0x18,0x7E,0x18,0x18,0x00,0x00,0x00,0x00,0x00,0x00,0x00],
    // 44 ','
    [0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x18,0x18,0x18,0x30,0x00,0x00,0x00],
    // 45 '-'
    [0x00,0x00,0x00,0x00,0x00,0x00,0x7E,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00],
    // 46 '.'
    [0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x18,0x18,0x00,0x00,0x00,0x00],
    // 47 '/'
    [0x00,0x00,0x02,0x06,0x0C,0x18,0x30,0x60,0xC0,0x80,0x00,0x00,0x00,0x00,0x00,0x00],
    // 48 '0'
    [0x00,0x00,0x3C,0x66,0xC3,0xC7,0xCF,0xDB,0xF3,0xE3,0x66,0x3C,0x00,0x00,0x00,0x00],
    // 49 '1'
    [0x00,0x00,0x18,0x38,0x78,0x18,0x18,0x18,0x18,0x18,0x18,0x7E,0x00,0x00,0x00,0x00],
    // 50 '2'
    [0x00,0x00,0x7C,0xC6,0x06,0x06,0x0C,0x18,0x30,0x60,0xC6,0xFE,0x00,0x00,0x00,0x00],
    // 51 '3'
    [0x00,0x00,0x7C,0xC6,0x06,0x06,0x3C,0x06,0x06,0x06,0xC6,0x7C,0x00,0x00,0x00,0x00],
    // 52 '4'
    [0x00,0x00,0x0C,0x1C,0x3C,0x6C,0xCC,0xFE,0x0C,0x0C,0x0C,0x1E,0x00,0x00,0x00,0x00],
    // 53 '5'
    [0x00,0x00,0xFE,0xC0,0xC0,0xFC,0x06,0x06,0x06,0x06,0xC6,0x7C,0x00,0x00,0x00,0x00],
    // 54 '6'
    [0x00,0x00,0x3C,0x60,0xC0,0xC0,0xFC,0xC6,0xC6,0xC6,0x66,0x3C,0x00,0x00,0x00,0x00],
    // 55 '7'
    [0x00,0x00,0xFE,0xC6,0x06,0x0C,0x18,0x18,0x30,0x30,0x30,0x30,0x00,0x00,0x00,0x00],
    // 56 '8'
    [0x00,0x00,0x7C,0xC6,0xC6,0xC6,0x7C,0xC6,0xC6,0xC6,0xC6,0x7C,0x00,0x00,0x00,0x00],
    // 57 '9'
    [0x00,0x00,0x7C,0xC6,0xC6,0xC6,0x7E,0x06,0x06,0x06,0x0C,0x78,0x00,0x00,0x00,0x00],
    // 58 ':'
    [0x00,0x00,0x00,0x00,0x18,0x18,0x00,0x00,0x00,0x18,0x18,0x00,0x00,0x00,0x00,0x00],
    // 59 ';'
    [0x00,0x00,0x00,0x00,0x18,0x18,0x00,0x00,0x00,0x18,0x18,0x30,0x00,0x00,0x00,0x00],
    // 60 '<'
    [0x00,0x00,0x00,0x0C,0x18,0x30,0x60,0x30,0x18,0x0C,0x00,0x00,0x00,0x00,0x00,0x00],
    // 61 '='
    [0x00,0x00,0x00,0x00,0x00,0x7E,0x00,0x00,0x7E,0x00,0x00,0x00,0x00,0x00,0x00,0x00],
    // 62 '>'
    [0x00,0x00,0x00,0x30,0x18,0x0C,0x06,0x0C,0x18,0x30,0x00,0x00,0x00,0x00,0x00,0x00],
    // 63 '?'
    [0x00,0x00,0x7C,0xC6,0x06,0x0C,0x18,0x18,0x18,0x00,0x18,0x18,0x00,0x00,0x00,0x00],
    // 64 '@'
    [0x00,0x00,0x7C,0xC6,0xC6,0xDE,0xDE,0xDE,0xDC,0xC0,0x66,0x3C,0x00,0x00,0x00,0x00],
    // 65 'A'
    [0x00,0x00,0x18,0x3C,0x66,0xC3,0xC3,0xFF,0xC3,0xC3,0xC3,0xC3,0x00,0x00,0x00,0x00],
    // 66 'B'
    [0x00,0x00,0xFC,0x66,0x66,0x66,0x7C,0x66,0x66,0x66,0x66,0xFC,0x00,0x00,0x00,0x00],
    // 67 'C'
    [0x00,0x00,0x3C,0x66,0xC3,0xC0,0xC0,0xC0,0xC0,0xC3,0x66,0x3C,0x00,0x00,0x00,0x00],
    // 68 'D'
    [0x00,0x00,0xF8,0x6C,0x66,0x63,0x63,0x63,0x63,0x66,0x6C,0xF8,0x00,0x00,0x00,0x00],
    // 69 'E'
    [0x00,0x00,0xFE,0x62,0x60,0x64,0x7C,0x64,0x60,0x60,0x62,0xFE,0x00,0x00,0x00,0x00],
    // 70 'F'
    [0x00,0x00,0xFE,0x62,0x60,0x64,0x7C,0x64,0x60,0x60,0x60,0xF0,0x00,0x00,0x00,0x00],
    // 71 'G'
    [0x00,0x00,0x3C,0x66,0xC3,0xC0,0xC0,0xCF,0xC3,0xC3,0x66,0x3E,0x00,0x00,0x00,0x00],
    // 72 'H'
    [0x00,0x00,0xC3,0xC3,0xC3,0xC3,0xFF,0xC3,0xC3,0xC3,0xC3,0xC3,0x00,0x00,0x00,0x00],
    // 73 'I'
    [0x00,0x00,0x7E,0x18,0x18,0x18,0x18,0x18,0x18,0x18,0x18,0x7E,0x00,0x00,0x00,0x00],
    // 74 'J'
    [0x00,0x00,0x3E,0x0C,0x0C,0x0C,0x0C,0x0C,0x0C,0xCC,0xCC,0x78,0x00,0x00,0x00,0x00],
    // 75 'K'
    [0x00,0x00,0xE6,0x66,0x6C,0x6C,0x78,0x78,0x6C,0x66,0x66,0xE6,0x00,0x00,0x00,0x00],
    // 76 'L'
    [0x00,0x00,0xF0,0x60,0x60,0x60,0x60,0x60,0x60,0x62,0x66,0xFE,0x00,0x00,0x00,0x00],
    // 77 'M'
    [0x00,0x00,0xC3,0xE7,0xFF,0xFF,0xDB,0xC3,0xC3,0xC3,0xC3,0xC3,0x00,0x00,0x00,0x00],
    // 78 'N'
    [0x00,0x00,0xC3,0xE3,0xF3,0xFB,0xDF,0xCF,0xC7,0xC3,0xC3,0xC3,0x00,0x00,0x00,0x00],
    // 79 'O'
    [0x00,0x00,0x3C,0x66,0xC3,0xC3,0xC3,0xC3,0xC3,0xC3,0x66,0x3C,0x00,0x00,0x00,0x00],
    // 80 'P'
    [0x00,0x00,0xFC,0x66,0x66,0x66,0x7C,0x60,0x60,0x60,0x60,0xF0,0x00,0x00,0x00,0x00],
    // 81 'Q'
    [0x00,0x00,0x3C,0x66,0xC3,0xC3,0xC3,0xC3,0xCB,0xCE,0x66,0x3B,0x00,0x00,0x00,0x00],
    // 82 'R'
    [0x00,0x00,0xFC,0x66,0x66,0x66,0x7C,0x6C,0x66,0x66,0x66,0xE6,0x00,0x00,0x00,0x00],
    // 83 'S'
    [0x00,0x00,0x7C,0xC6,0xC0,0x60,0x3C,0x06,0x06,0xC6,0xC6,0x7C,0x00,0x00,0x00,0x00],
    // 84 'T'
    [0x00,0x00,0xFF,0x99,0x18,0x18,0x18,0x18,0x18,0x18,0x18,0x3C,0x00,0x00,0x00,0x00],
    // 85 'U'
    [0x00,0x00,0xC3,0xC3,0xC3,0xC3,0xC3,0xC3,0xC3,0xC3,0x66,0x3C,0x00,0x00,0x00,0x00],
    // 86 'V'
    [0x00,0x00,0xC3,0xC3,0xC3,0xC3,0x66,0x66,0x66,0x3C,0x18,0x18,0x00,0x00,0x00,0x00],
    // 87 'W'
    [0x00,0x00,0xC3,0xC3,0xC3,0xC3,0xDB,0xFF,0xFF,0xE7,0xC3,0xC3,0x00,0x00,0x00,0x00],
    // 88 'X'
    [0x00,0x00,0xC3,0xC3,0x66,0x3C,0x18,0x3C,0x66,0xC3,0xC3,0xC3,0x00,0x00,0x00,0x00],
    // 89 'Y'
    [0x00,0x00,0xC3,0xC3,0x66,0x66,0x3C,0x18,0x18,0x18,0x18,0x3C,0x00,0x00,0x00,0x00],
    // 90 'Z'
    [0x00,0x00,0xFE,0xC6,0x0C,0x18,0x30,0x60,0xC0,0xC2,0xC6,0xFE,0x00,0x00,0x00,0x00],
    // 91 '['
    [0x00,0x3C,0x30,0x30,0x30,0x30,0x30,0x30,0x30,0x30,0x30,0x3C,0x00,0x00,0x00,0x00],
    // 92 '\'
    [0x00,0x00,0x80,0xC0,0x60,0x30,0x18,0x0C,0x06,0x02,0x00,0x00,0x00,0x00,0x00,0x00],
    // 93 ']'
    [0x00,0x3C,0x0C,0x0C,0x0C,0x0C,0x0C,0x0C,0x0C,0x0C,0x0C,0x3C,0x00,0x00,0x00,0x00],
    // 94 '^'
    [0x00,0x18,0x3C,0x66,0xC3,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00],
    // 95 '_'
    [0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0xFF,0x00,0x00,0x00],
    // 96 '`'
    [0x00,0x30,0x18,0x0C,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00],
    // 97 'a'
    [0x00,0x00,0x00,0x00,0x00,0x78,0x0C,0x7C,0xCC,0xCC,0xCC,0x76,0x00,0x00,0x00,0x00],
    // 98 'b'
    [0x00,0x00,0xE0,0x60,0x60,0x7C,0x66,0x66,0x66,0x66,0x66,0xDC,0x00,0x00,0x00,0x00],
    // 99 'c'
    [0x00,0x00,0x00,0x00,0x00,0x7C,0xC6,0xC0,0xC0,0xC0,0xC6,0x7C,0x00,0x00,0x00,0x00],
    // 100 'd'
    [0x00,0x00,0x1C,0x0C,0x0C,0x7C,0xCC,0xCC,0xCC,0xCC,0xCC,0x76,0x00,0x00,0x00,0x00],
    // 101 'e'
    [0x00,0x00,0x00,0x00,0x00,0x7C,0xC6,0xFE,0xC0,0xC0,0xC6,0x7C,0x00,0x00,0x00,0x00],
    // 102 'f'
    [0x00,0x00,0x1E,0x36,0x30,0x7C,0x30,0x30,0x30,0x30,0x30,0x78,0x00,0x00,0x00,0x00],
    // 103 'g'
    [0x00,0x00,0x00,0x00,0x00,0x76,0xCC,0xCC,0xCC,0xCC,0x7C,0x0C,0xCC,0x78,0x00,0x00],
    // 104 'h'
    [0x00,0x00,0xE0,0x60,0x60,0x7C,0x66,0x66,0x66,0x66,0x66,0xE6,0x00,0x00,0x00,0x00],
    // 105 'i'
    [0x00,0x00,0x18,0x18,0x00,0x38,0x18,0x18,0x18,0x18,0x18,0x3C,0x00,0x00,0x00,0x00],
    // 106 'j'
    [0x00,0x00,0x0C,0x0C,0x00,0x1C,0x0C,0x0C,0x0C,0x0C,0x0C,0x0C,0xCC,0x78,0x00,0x00],
    // 107 'k'
    [0x00,0x00,0xE0,0x60,0x60,0x66,0x6C,0x78,0x78,0x6C,0x66,0xE6,0x00,0x00,0x00,0x00],
    // 108 'l'
    [0x00,0x00,0x38,0x18,0x18,0x18,0x18,0x18,0x18,0x18,0x18,0x3C,0x00,0x00,0x00,0x00],
    // 109 'm'
    [0x00,0x00,0x00,0x00,0x00,0xFE,0xDB,0xDB,0xDB,0xDB,0xDB,0xDB,0x00,0x00,0x00,0x00],
    // 110 'n'
    [0x00,0x00,0x00,0x00,0x00,0xDC,0x66,0x66,0x66,0x66,0x66,0x66,0x00,0x00,0x00,0x00],
    // 111 'o'
    [0x00,0x00,0x00,0x00,0x00,0x7C,0xC6,0xC6,0xC6,0xC6,0xC6,0x7C,0x00,0x00,0x00,0x00],
    // 112 'p'
    [0x00,0x00,0x00,0x00,0x00,0xDC,0x66,0x66,0x66,0x66,0x7C,0x60,0x60,0xF0,0x00,0x00],
    // 113 'q'
    [0x00,0x00,0x00,0x00,0x00,0x76,0xCC,0xCC,0xCC,0xCC,0x7C,0x0C,0x0C,0x1E,0x00,0x00],
    // 114 'r'
    [0x00,0x00,0x00,0x00,0x00,0xDC,0x76,0x60,0x60,0x60,0x60,0xF0,0x00,0x00,0x00,0x00],
    // 115 's'
    [0x00,0x00,0x00,0x00,0x00,0x7C,0xC6,0x60,0x3C,0x06,0xC6,0x7C,0x00,0x00,0x00,0x00],
    // 116 't'
    [0x00,0x00,0x30,0x30,0x30,0x7C,0x30,0x30,0x30,0x30,0x36,0x1C,0x00,0x00,0x00,0x00],
    // 117 'u'
    [0x00,0x00,0x00,0x00,0x00,0xCC,0xCC,0xCC,0xCC,0xCC,0xCC,0x76,0x00,0x00,0x00,0x00],
    // 118 'v'
    [0x00,0x00,0x00,0x00,0x00,0xC3,0xC3,0x66,0x66,0x3C,0x18,0x18,0x00,0x00,0x00,0x00],
    // 119 'w'
    [0x00,0x00,0x00,0x00,0x00,0xC3,0xC3,0xDB,0xDB,0xFF,0x66,0x66,0x00,0x00,0x00,0x00],
    // 120 'x'
    [0x00,0x00,0x00,0x00,0x00,0xC6,0x6C,0x38,0x38,0x6C,0xC6,0xC6,0x00,0x00,0x00,0x00],
    // 121 'y'
    [0x00,0x00,0x00,0x00,0x00,0xCC,0xCC,0xCC,0xCC,0xCC,0x7C,0x0C,0xCC,0x78,0x00,0x00],
    // 122 'z'
    [0x00,0x00,0x00,0x00,0x00,0xFE,0xCC,0x18,0x30,0x60,0xC6,0xFE,0x00,0x00,0x00,0x00],
    // 123 '{'
    [0x00,0x1C,0x30,0x30,0x30,0x60,0xC0,0x60,0x30,0x30,0x30,0x1C,0x00,0x00,0x00,0x00],
    // 124 '|'
    [0x00,0x18,0x18,0x18,0x18,0x18,0x18,0x18,0x18,0x18,0x18,0x18,0x00,0x00,0x00,0x00],
    // 125 '}'
    [0x00,0x38,0x0C,0x0C,0x0C,0x06,0x03,0x06,0x0C,0x0C,0x0C,0x38,0x00,0x00,0x00,0x00],
    // 126 '~'
    [0x00,0x00,0x00,0x00,0x00,0x76,0xDC,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00],
];

/// Axis-aligned rectangle in HUD pixel coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HudRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl HudRect {
    pub const fn contains(self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    pub const fn intersects(self, other: Self) -> bool {
        self.x < other.x + other.w
            && self.x + self.w > other.x
            && self.y < other.y + other.h
            && self.y + self.h > other.y
    }
}

/// Interactive hit-boxes computed for one Stress-Lab row.
#[derive(Clone, Copy, Debug, Default)]
pub struct HudRowLayout {
    pub item: usize,
    pub row_rect: HudRect,
    pub dec_rect: HudRect,
    pub inc_rect: HudRect,
    pub slider_rect: HudRect,
}

/// Computed HUD geometry for a given viewport size, supporting hit-testing & overlap checks.
#[derive(Clone, Debug)]
pub struct HudLayout {
    pub width: u32,
    pub height: u32,
    pub scale: i32,
    pub panel_rect: HudRect,
    pub header_rect: HudRect,
    pub viewport_rect: HudRect,
    pub footer_rect: HudRect,
    pub telemetry_rect: HudRect,
    pub hide_button_rect: HudRect,
    pub mini_toggle_rect: HudRect,
    pub row_h: i32,
    pub visible_rows: usize,
    pub scroll_offset: usize,
    pub can_scroll_up: bool,
    pub can_scroll_down: bool,
    pub rows: Vec<HudRowLayout>,
}

/// Persistent interactive HUD state.
#[derive(Clone, Debug)]
pub struct HudState {
    pub visible: bool,
    pub selected_idx: usize,
    pub hovered_idx: Option<usize>,
    pub scroll_offset: usize,
    pub dirty: bool,
}

impl Default for HudState {
    fn default() -> Self {
        Self {
            visible: true,
            selected_idx: 0,
            hovered_idx: None,
            scroll_offset: 0,
            dirty: true,
        }
    }
}

impl HudState {
    pub fn move_selection(&mut self, delta: i32) {
        let count = HudItem::COUNT as i32;
        let mut next = self.selected_idx as i32;
        for _ in 0..count {
            next = (next + delta).rem_euclid(count);
            if HudItem::from_index(next as usize).is_editable() {
                self.selected_idx = next as usize;
                self.dirty = true;
                return;
            }
        }
    }

    /// Adjusts `scroll_offset` so `selected_idx` stays inside the visible row window.
    pub fn ensure_selected_visible(&mut self, visible_rows: usize) {
        let vis = visible_rows.clamp(1, HudItem::COUNT);
        let max_scroll = HudItem::COUNT.saturating_sub(vis);
        if self.selected_idx < self.scroll_offset {
            self.scroll_offset = self.selected_idx;
        } else if self.selected_idx >= self.scroll_offset + vis {
            self.scroll_offset = self.selected_idx + 1 - vis;
        }
        self.scroll_offset = self.scroll_offset.min(max_scroll);
    }

    /// Scrolls the visible row window by `delta` rows, clamping within valid bounds.
    pub fn scroll_by(&mut self, delta: i32, visible_rows: usize) {
        let vis = visible_rows.clamp(1, HudItem::COUNT);
        let max_scroll = HudItem::COUNT.saturating_sub(vis) as i32;
        let next = (self.scroll_offset as i32 + delta).clamp(0, max_scroll) as usize;
        if next != self.scroll_offset {
            self.scroll_offset = next;
            self.dirty = true;
        }
    }
}

/// Computes responsive integer-scaled HUD layout rects without overlapping panels.
pub fn compute_hud_layout(width: u32, height: u32) -> HudLayout {
    compute_hud_layout_with_scroll(width, height, 0, None)
}

/// Computes responsive HUD layout with explicit scroll window and optional selected-row auto-follow.
pub fn compute_hud_layout_with_scroll(
    width: u32,
    height: u32,
    scroll_offset: usize,
    selected_idx: Option<usize>,
) -> HudLayout {
    let w = width.max(640) as i32;
    let h = height.max(480) as i32;
    // Exact integer scaling: 1x at <=1080p (or narrow viewports), 2x at 1440p, 3x at 4K
    let scale = if h >= 2000 && w >= 2800 {
        3
    } else if h >= 1350 && w >= 1900 {
        2
    } else {
        1
    };

    let compact = h < 900 * scale;
    let margin = if h < 680 && scale == 1 { 8 } else { 16 * scale };
    let header_h = if compact { 38 * scale } else { 48 * scale };
    let footer_h = if compact { 28 * scale } else { 36 * scale };
    let list_top_pad = 4 * scale;
    let list_bot_pad = 4 * scale;
    let border_pad = 2 * scale;
    let min_row_h = 22 * scale;
    let ideal_row_h = if compact && scale == 1 {
        24
    } else {
        34 * scale
    };

    let max_panel_h = (h - margin * 2)
        .max(header_h + footer_h + min_row_h + list_top_pad + list_bot_pad + border_pad);
    let max_list_h = (max_panel_h - header_h - footer_h - list_top_pad - list_bot_pad - border_pad)
        .max(min_row_h);

    // Dynamically size row_h so all 23 rows fit cleanly across 720p, 1080p, 1440p, and 4K,
    // and fall back to smooth scrolling/clipping on extra-short viewports.
    let row_h = (max_list_h / (HudItem::COUNT as i32)).clamp(min_row_h, ideal_row_h);
    let visible_rows = ((max_list_h / row_h) as usize).clamp(1, HudItem::COUNT);
    let panel_h = (header_h
        + footer_h
        + list_top_pad
        + list_bot_pad
        + border_pad
        + (visible_rows as i32) * row_h)
        .min(h - margin * 2);

    let max_scroll = HudItem::COUNT.saturating_sub(visible_rows);
    let mut eff_scroll = scroll_offset.min(max_scroll);
    if let Some(sel) = selected_idx {
        let sel_clamped = sel.min(HudItem::COUNT - 1);
        if sel_clamped < eff_scroll {
            eff_scroll = sel_clamped;
        } else if sel_clamped >= eff_scroll + visible_rows {
            eff_scroll = sel_clamped + 1 - visible_rows;
        }
        eff_scroll = eff_scroll.min(max_scroll);
    }
    let can_scroll_up = eff_scroll > 0;
    let can_scroll_down = eff_scroll + visible_rows < HudItem::COUNT;
    let has_scrollbar = visible_rows < HudItem::COUNT;

    let base_panel_w = if compact && scale == 1 {
        684
    } else if scale == 1 {
        736
    } else {
        696 * scale
    };
    let base_tele_w = if compact && scale == 1 {
        442
    } else {
        498 * scale
    };
    let (panel_w, tele_w) = if w >= base_panel_w + base_tele_w + margin * 3 {
        (base_panel_w, base_tele_w)
    } else {
        let avail = (w - margin * 3).max(400);
        let tw = (avail * 38 / 100).clamp(240, base_tele_w);
        let pw = (avail - tw).max(320);
        (pw.min(w - margin * 2), tw)
    };

    let panel_rect = HudRect {
        x: margin,
        y: margin,
        w: panel_w,
        h: panel_h,
    };
    let header_rect = HudRect {
        x: panel_rect.x,
        y: panel_rect.y,
        w: panel_rect.w,
        h: header_h,
    };
    let footer_rect = HudRect {
        x: panel_rect.x + 2 * scale,
        y: panel_rect.y + panel_rect.h - footer_h - 2 * scale,
        w: panel_rect.w - 4 * scale,
        h: footer_h,
    };
    let vp_y = panel_rect.y + header_h + list_top_pad;
    let viewport_rect = HudRect {
        x: panel_rect.x + 2 * scale,
        y: vp_y,
        w: panel_rect.w - 4 * scale,
        h: (footer_rect.y - vp_y - list_bot_pad).max(row_h),
    };

    let hide_w = 104 * scale;
    let hide_h = (24 * scale).min(header_h - 8 * scale);
    let hide_button_rect = HudRect {
        x: panel_rect.x + panel_rect.w - hide_w - 12 * scale,
        y: panel_rect.y + (header_h - hide_h) / 2,
        w: hide_w,
        h: hide_h,
    };

    let tele_h = if compact && scale == 1 {
        310
    } else {
        348 * scale
    }
    .min(h - margin * 2);
    let telemetry_rect = HudRect {
        x: (w - tele_w - margin).max(panel_rect.x + panel_rect.w + margin),
        y: margin,
        w: tele_w,
        h: tele_h,
    };

    let mini_toggle_rect = HudRect {
        x: margin,
        y: margin,
        w: (224 * scale).min(w - margin * 2),
        h: 34 * scale,
    };

    let scrollbar_reserve = if has_scrollbar { 12 * scale } else { 0 };
    let mut rows = Vec::with_capacity(visible_rows);
    let mut ry = viewport_rect.y;
    let btn_w = (28 * scale).min(panel_w / 14).max(18);
    let btn_h = (row_h - 4 * scale).max(16);
    let right_pad = 12 * scale + scrollbar_reserve;
    let inc_x = panel_rect.x + panel_rect.w - right_pad - btn_w;
    let val_w = if compact && scale == 1 {
        236
    } else {
        270 * scale
    }
    .min((panel_rect.w * 42) / 100);
    let dec_x = inc_x - val_w - btn_w;

    for idx in eff_scroll..(eff_scroll + visible_rows).min(HudItem::COUNT) {
        let item = HudItem::from_index(idx);
        let row_rect = HudRect {
            x: panel_rect.x + 8 * scale,
            y: ry,
            w: panel_rect.w - 16 * scale - scrollbar_reserve,
            h: (row_h - 2 * scale).max(16),
        };
        let by = ry + (row_rect.h - btn_h) / 2;
        let (dec_rect, inc_rect, slider_rect) = if item == HudItem::RcasSharpness {
            let sx = dec_x + btn_w + 8 * scale;
            let sw = inc_x - sx - 58 * scale;
            (
                HudRect {
                    x: dec_x,
                    y: by,
                    w: btn_w,
                    h: btn_h,
                },
                HudRect {
                    x: inc_x,
                    y: by,
                    w: btn_w,
                    h: btn_h,
                },
                HudRect {
                    x: sx,
                    y: by + 4 * scale,
                    w: sw.max(40),
                    h: (btn_h - 8 * scale).max(10),
                },
            )
        } else if item.is_editable() && !item.is_action_button() {
            (
                HudRect {
                    x: dec_x,
                    y: by,
                    w: btn_w,
                    h: btn_h,
                },
                HudRect {
                    x: inc_x,
                    y: by,
                    w: btn_w,
                    h: btn_h,
                },
                HudRect::default(),
            )
        } else {
            (HudRect::default(), HudRect::default(), HudRect::default())
        };

        rows.push(HudRowLayout {
            item: idx,
            row_rect,
            dec_rect,
            inc_rect,
            slider_rect,
        });
        ry += row_h;
    }

    HudLayout {
        width: width.max(640),
        height: height.max(480),
        scale,
        panel_rect,
        header_rect,
        viewport_rect,
        footer_rect,
        telemetry_rect,
        hide_button_rect,
        mini_toggle_rect,
        row_h,
        visible_rows,
        scroll_offset: eff_scroll,
        can_scroll_up,
        can_scroll_down,
        rows,
    }
}

/// Processes a mouse click `(mx, my)` against the computed HUD layout, returning `(consumed, action)`.
pub fn handle_hud_mouse_click(
    layout: &HudLayout,
    hud: &mut HudState,
    settings: &mut LabSettings,
    mx: i32,
    my: i32,
) -> (bool, HudAction) {
    if !hud.visible {
        if layout.mini_toggle_rect.contains(mx, my) {
            hud.visible = true;
            hud.dirty = true;
            return (true, HudAction::None);
        }
        return (false, HudAction::None);
    }

    if layout.hide_button_rect.contains(mx, my) {
        hud.visible = false;
        hud.dirty = true;
        return (true, HudAction::None);
    }

    for row in &layout.rows {
        if !row.row_rect.contains(mx, my) {
            continue;
        }
        let item = HudItem::from_index(row.item);
        if !item.is_editable() {
            return (true, HudAction::None);
        }
        hud.selected_idx = row.item;
        hud.dirty = true;

        if row.slider_rect.w > 0 && row.slider_rect.contains(mx, my) {
            let rel = ((mx - row.slider_rect.x) as f32 / row.slider_rect.w as f32).clamp(0.0, 1.0);
            let snapped = ((rel * 10.0).round() as u32) * 10;
            settings.rcas_sharpness_pct = snapped.min(100);
            return (true, HudAction::SettingChanged);
        }
        if row.dec_rect.w > 0 && row.dec_rect.contains(mx, my) {
            return (true, settings.apply_hud_step(item, -1));
        }
        if row.inc_rect.w > 0 && row.inc_rect.contains(mx, my) {
            return (true, settings.apply_hud_step(item, 1));
        }
        return (true, settings.apply_hud_step(item, 1));
    }

    if layout.panel_rect.contains(mx, my) || layout.telemetry_rect.contains(mx, my) {
        return (true, HudAction::None);
    }
    (false, HudAction::None)
}

/// Updates hover highlight for `(mx, my)` and returns true if hover changed.
pub fn handle_hud_mouse_move(layout: &HudLayout, hud: &mut HudState, mx: i32, my: i32) -> bool {
    let next_hover = if hud.visible {
        layout
            .rows
            .iter()
            .find(|r| r.row_rect.contains(mx, my))
            .map(|r| r.item)
    } else {
        None
    };
    if next_hover != hud.hovered_idx {
        hud.hovered_idx = next_hover;
        hud.dirty = true;
        true
    } else {
        false
    }
}

/// Renders the transparent RGBA8 HUD overlay (`width * height * 4` bytes) cleanly.
pub fn render_hud_overlay_rgba(
    width: u32,
    height: u32,
    hud: &HudState,
    settings: &LabSettings,
    telemetry: &TelemetrySnapshot,
) -> (Vec<u8>, HudLayout) {
    let layout =
        compute_hud_layout_with_scroll(width, height, hud.scroll_offset, Some(hud.selected_idx));
    let mut canvas = vec![0u8; (width as usize) * (height as usize) * 4];
    paint_hud_into_rgba(
        width,
        height,
        &mut canvas,
        &layout,
        hud,
        settings,
        telemetry,
        false,
    );
    (canvas, layout)
}

/// Composites the HUD directly onto an existing opaque scene RGBA8 buffer (`--capture-hud` / GDI fallback).
pub fn composite_hud_over_rgba(
    width: u32,
    height: u32,
    scene_rgba: &mut [u8],
    hud: &HudState,
    settings: &LabSettings,
    telemetry: &TelemetrySnapshot,
) -> HudLayout {
    let layout =
        compute_hud_layout_with_scroll(width, height, hud.scroll_offset, Some(hud.selected_idx));
    paint_hud_into_rgba(
        width, height, scene_rgba, &layout, hud, settings, telemetry, true,
    );
    layout
}

// Warm, crisp, high-contrast solid palette (zero neon blur slop)
const COL_CARD_BG: [u8; 4] = [247, 243, 234, 236];
const COL_HEADER_BG: [u8; 4] = [26, 48, 78, 248];
const COL_ACCENT_GOLD: [u8; 4] = [217, 128, 28, 255];
const COL_BORDER: [u8; 4] = [44, 62, 88, 255];
const COL_ROW_ALT: [u8; 4] = [239, 233, 221, 240];
const COL_ROW_SELECTED: [u8; 4] = [233, 215, 180, 255];
const COL_ROW_HOVER: [u8; 4] = [240, 229, 206, 248];
const COL_INK: [u8; 4] = [22, 30, 42, 255];
const COL_INK_MUTED: [u8; 4] = [96, 108, 124, 255];
const COL_WHITE: [u8; 4] = [255, 255, 255, 255];
const COL_BTN_BG: [u8; 4] = [225, 218, 204, 255];
const COL_BTN_BORDER: [u8; 4] = [120, 134, 152, 255];
const COL_ACTION_BG: [u8; 4] = [30, 74, 118, 255];
const COL_PASS: [u8; 4] = [18, 128, 62, 255];
const COL_WARN: [u8; 4] = [194, 88, 18, 255];
const COL_DISABLED_BG: [u8; 4] = [222, 220, 215, 224];
const COL_DISABLED_INK: [u8; 4] = [118, 124, 134, 255];
const COL_GRAPH_BG: [u8; 4] = [233, 228, 216, 255];
const COL_GRAPH_BAR: [u8; 4] = [44, 108, 168, 255];
const COL_GRAPH_PEAK: [u8; 4] = [217, 128, 28, 255];

#[allow(clippy::too_many_arguments)]
fn paint_hud_into_rgba(
    w: u32,
    h: u32,
    buf: &mut [u8],
    layout: &HudLayout,
    hud: &HudState,
    settings: &LabSettings,
    tele: &TelemetrySnapshot,
    blend_over_existing: bool,
) {
    let mut ctx = DrawCtx {
        w: w as i32,
        h: h as i32,
        buf,
        blend_over_existing,
        clip: None,
    };
    let sc = layout.scale;

    // Always render the compact Telemetry Corner Widget on top-right
    paint_telemetry_widget(&mut ctx, layout, settings, tele);

    if !hud.visible {
        let mr = layout.mini_toggle_rect;
        ctx.fill_rect(mr, COL_HEADER_BG);
        ctx.stroke_rect(mr, sc, COL_ACCENT_GOLD);
        ctx.draw_text(
            mr.x + 12 * sc,
            mr.y + (mr.h - 16 * sc) / 2,
            sc,
            "Tab / F1: Open Stress Lab",
            COL_WHITE,
        );
        return;
    }

    let pr = layout.panel_rect;
    ctx.fill_rect(pr, COL_CARD_BG);
    ctx.stroke_rect(pr, (2 * sc).max(1), COL_BORDER);

    let header_rect = layout.header_rect;
    let header_h = header_rect.h;
    ctx.fill_rect(header_rect, COL_HEADER_BG);
    ctx.fill_rect(
        HudRect {
            x: pr.x,
            y: pr.y + header_h - 3 * sc,
            w: pr.w,
            h: 3 * sc,
        },
        COL_ACCENT_GOLD,
    );

    let title_y = pr.y + (header_h - 16 * sc) / 2;
    let title_txt = if layout.visible_rows < HudItem::COUNT {
        let first = layout.scroll_offset + 1;
        let last = (layout.scroll_offset + layout.visible_rows).min(HudItem::COUNT);
        format!(
            "LAYERBENCH v0.4.1 | STRESS LAB ({first}-{last}/{})",
            HudItem::COUNT
        )
    } else {
        "LAYERBENCH v0.4.1 | ADAPTIVE STRESS LAB".to_string()
    };
    ctx.clip = Some(HudRect {
        x: header_rect.x,
        y: header_rect.y,
        w: (layout.hide_button_rect.x - header_rect.x - 6 * sc).max(40),
        h: header_rect.h,
    });
    ctx.draw_text(pr.x + 14 * sc, title_y, sc, &title_txt, COL_WHITE);
    ctx.clip = None;

    // Hide button
    let hb = layout.hide_button_rect;
    ctx.fill_rect(hb, [44, 74, 114, 255]);
    ctx.stroke_rect(hb, sc, COL_ACCENT_GOLD);
    ctx.draw_text(
        hb.x + 10 * sc,
        hb.y + (hb.h - 16 * sc) / 2,
        sc,
        "Tab: Hide",
        COL_WHITE,
    );

    // Clip all row drawing strictly to the dedicated scroll viewport above the footer
    ctx.clip = Some(layout.viewport_rect);
    for row in &layout.rows {
        let item = HudItem::from_index(row.item);
        let is_selected = hud.selected_idx == row.item && item.is_editable();
        let is_hovered = hud.hovered_idx == Some(row.item) && item.is_editable();

        let bg = if !item.is_editable() {
            COL_DISABLED_BG
        } else if is_selected {
            COL_ROW_SELECTED
        } else if is_hovered {
            COL_ROW_HOVER
        } else if row.item % 2 == 1 {
            COL_ROW_ALT
        } else {
            COL_CARD_BG
        };
        ctx.fill_rect(row.row_rect, bg);

        if is_selected {
            ctx.fill_rect(
                HudRect {
                    x: row.row_rect.x,
                    y: row.row_rect.y,
                    w: 4 * sc,
                    h: row.row_rect.h,
                },
                COL_ACCENT_GOLD,
            );
        }

        let ty = row.row_rect.y + (row.row_rect.h - 16 * sc) / 2;
        let val_str = settings.format_item_value(item, &tele.bursts);

        if item == HudItem::VendorPlugins {
            let label = format!("{}  ->  {}", item.title(), val_str);
            ctx.draw_text(row.row_rect.x + 10 * sc, ty, sc, &label, COL_DISABLED_INK);
            continue;
        }

        if item.is_action_button() {
            let btn_w = (row.row_rect.w * 56) / 100;
            let btn_rect = HudRect {
                x: row.row_rect.x + 10 * sc,
                y: row.row_rect.y + 2 * sc,
                w: btn_w,
                h: row.row_rect.h - 4 * sc,
            };
            ctx.fill_rect(
                btn_rect,
                if is_selected {
                    [20, 92, 148, 255]
                } else {
                    COL_ACTION_BG
                },
            );
            ctx.stroke_rect(btn_rect, sc, COL_BORDER);
            ctx.draw_text(
                btn_rect.x + 10 * sc,
                btn_rect.y + (btn_rect.h - 16 * sc) / 2,
                sc,
                item.title(),
                COL_WHITE,
            );
            let badge_col = if val_str.starts_with("PASS") {
                COL_PASS
            } else if val_str.starts_with("FAIL") {
                [185, 28, 28, 255]
            } else {
                COL_INK_MUTED
            };
            ctx.draw_text(
                btn_rect.x + btn_rect.w + 14 * sc,
                ty,
                sc,
                &val_str,
                badge_col,
            );
            continue;
        }

        // Standard setting row: Label + [<] value [>]
        let idx_label = format!("{:>2}. {}", row.item + 1, item.title());
        ctx.draw_text(row.row_rect.x + 10 * sc, ty, sc, &idx_label, COL_INK);

        // Stepper buttons
        for (rect, sym) in [(row.dec_rect, "<"), (row.inc_rect, ">")] {
            ctx.fill_rect(rect, COL_BTN_BG);
            ctx.stroke_rect(rect, sc, COL_BTN_BORDER);
            ctx.draw_text(
                rect.x + (rect.w - 8 * sc) / 2,
                rect.y + (rect.h - 16 * sc) / 2,
                sc,
                sym,
                COL_INK,
            );
        }

        if item == HudItem::RcasSharpness && row.slider_rect.w > 0 {
            let sr = row.slider_rect;
            ctx.fill_rect(sr, COL_GRAPH_BG);
            ctx.stroke_rect(sr, sc, COL_BTN_BORDER);
            let fill_w = ((sr.w - 2 * sc).max(0) as u32 * settings.rcas_sharpness_pct / 100) as i32;
            if fill_w > 0 {
                ctx.fill_rect(
                    HudRect {
                        x: sr.x + sc,
                        y: sr.y + sc,
                        w: fill_w,
                        h: (sr.h - 2 * sc).max(1),
                    },
                    COL_GRAPH_BAR,
                );
            }
            ctx.draw_text(sr.x + sr.w + 8 * sc, ty, sc, &val_str, COL_INK);
        } else {
            let val_col = if val_str == "Unavailable" {
                COL_INK_MUTED
            } else if val_str.starts_with("ON")
                || val_str.starts_with("RT ")
                || val_str.contains("4K")
                || val_str.contains("Budget")
            {
                COL_PASS
            } else if (val_str.starts_with('+') && val_str != "+0 MiB")
                || val_str.starts_with("Heavy")
                || val_str.starts_with("Extreme")
            {
                COL_WARN
            } else {
                COL_INK
            };
            let val_x = row.dec_rect.x + row.dec_rect.w + 10 * sc;
            ctx.draw_text(val_x, ty, sc, &val_str, val_col);
        }
    }

    // Crisp scrollbar indicator when viewport is clipped/scrolled
    if layout.visible_rows < HudItem::COUNT {
        let vp = layout.viewport_rect;
        let track = HudRect {
            x: vp.x + vp.w - 10 * sc,
            y: vp.y + 2 * sc,
            w: 6 * sc,
            h: (vp.h - 4 * sc).max(16),
        };
        ctx.fill_rect(track, COL_GRAPH_BG);
        let thumb_h = ((track.h * layout.visible_rows as i32) / HudItem::COUNT as i32)
            .max(18 * sc)
            .min(track.h);
        let max_scroll = HudItem::COUNT.saturating_sub(layout.visible_rows).max(1);
        let thumb_y =
            track.y + ((track.h - thumb_h) * layout.scroll_offset as i32) / max_scroll as i32;
        ctx.fill_rect(
            HudRect {
                x: track.x,
                y: thumb_y,
                w: track.w,
                h: thumb_h,
            },
            COL_ACCENT_GOLD,
        );
    }
    ctx.clip = None;

    // Reserved non-overlapping footer controls legend
    let foot_rect = layout.footer_rect;
    ctx.fill_rect(foot_rect, [234, 227, 213, 245]);
    ctx.fill_rect(
        HudRect {
            x: foot_rect.x,
            y: foot_rect.y,
            w: foot_rect.w,
            h: sc,
        },
        COL_BTN_BORDER,
    );
    let full_footer = "1-4:Res Up/Dn/Lt/Rt/Ent:Edit WASD+QE:Cam Space:Pause R:Burst Esc:Quit";
    let short_footer = "1-4:Res Arrows/Ent:Edit WASD:Cam Space:Pause R:Burst Esc:Quit";
    let foot_txt = if (full_footer.len() as i32) * 9 * sc + 20 * sc <= foot_rect.w {
        full_footer
    } else {
        short_footer
    };
    ctx.clip = Some(foot_rect);
    ctx.draw_text(
        foot_rect.x + 12 * sc,
        foot_rect.y + (foot_rect.h - 16 * sc) / 2,
        sc,
        foot_txt,
        COL_INK_MUTED,
    );
}

fn paint_telemetry_widget(
    ctx: &mut DrawCtx<'_>,
    layout: &HudLayout,
    settings: &LabSettings,
    tele: &TelemetrySnapshot,
) {
    let sc = layout.scale;
    let tr = layout.telemetry_rect;
    ctx.fill_rect(tr, COL_CARD_BG);
    ctx.stroke_rect(tr, (2 * sc).max(1), COL_BORDER);

    let hdr_h = 34 * sc;
    ctx.fill_rect(
        HudRect {
            x: tr.x,
            y: tr.y,
            w: tr.w,
            h: hdr_h,
        },
        COL_HEADER_BG,
    );
    ctx.fill_rect(
        HudRect {
            x: tr.x,
            y: tr.y + hdr_h - 3 * sc,
            w: tr.w,
            h: 3 * sc,
        },
        COL_ACCENT_GOLD,
    );
    let paused_str = if tele.paused { " | PAUSED" } else { "" };
    let hdr_txt = format!("TELEMETRY | {}{}", tele.backend_tag, paused_str);
    ctx.draw_text(
        tr.x + 12 * sc,
        tr.y + (hdr_h - 16 * sc) / 2,
        sc,
        &hdr_txt,
        COL_WHITE,
    );

    let pad = 12 * sc;
    let mut y = tr.y + hdr_h + 10 * sc;

    // Big 2x FPS readout + GPU ms
    let fps_str = format!("{:>5.1} FPS", tele.fps);
    ctx.draw_text(tr.x + pad, y, sc * 2, &fps_str, COL_INK);

    let ms_str = format!("GPU {:>5.2} ms", tele.gpu_ms);
    ctx.draw_text(
        tr.x + tr.w - pad - (ms_str.len() as i32 * 9 * sc),
        y + 4 * sc,
        sc,
        &ms_str,
        COL_GRAPH_BAR,
    );
    let frame_str = format!("Frm {:>5.2} ms", tele.frame_ms);
    ctx.draw_text(
        tr.x + tr.w - pad - (frame_str.len() as i32 * 9 * sc),
        y + 20 * sc,
        sc,
        &frame_str,
        COL_INK_MUTED,
    );
    y += 38 * sc;

    // 1% / 0.1% / 0.01% Low line
    let lows = format!(
        "1% {:>4.1} | 0.1% {:>4.1} | 0.01% {:>4.1} FPS",
        tele.one_pct_low_fps, tele.point_one_pct_low_fps, tele.low_0_01pct_fps
    );
    ctx.draw_text(tr.x + pad, y, sc, &lows, COL_INK);
    y += 22 * sc;

    // Frametime Sparkline Graph
    let peak_ms = tele
        .frametime_history_ms
        .iter()
        .copied()
        .fold(0.5f32, f32::max);
    let max_ms = (peak_ms * 1.45).clamp(2.0, 60.0);
    let scale_lbl = if max_ms < 10.0 {
        format!(
            "History (0..{max_ms:.1}ms) Max:{:.1} H33:{}",
            tele.max_frame_ms, tele.hitch_count_33ms
        )
    } else {
        format!(
            "History (0..{max_ms:.0}ms) Max:{:.1} H33:{}",
            tele.max_frame_ms, tele.hitch_count_33ms
        )
    };
    ctx.draw_text(tr.x + pad, y, sc, &scale_lbl, COL_INK_MUTED);
    y += 18 * sc;

    let graph_rect = HudRect {
        x: tr.x + pad,
        y,
        w: tr.w - pad * 2,
        h: 64 * sc,
    };
    ctx.fill_rect(graph_rect, COL_GRAPH_BG);
    ctx.stroke_rect(graph_rect, sc, COL_BTN_BORDER);

    // 16.67ms 60Hz reference dashed line (when in range)
    if max_ms >= 16.67 {
        let ref_y = graph_rect.y + graph_rect.h
            - 2 * sc
            - ((16.67 / max_ms).clamp(0.0, 1.0) * (graph_rect.h - 6 * sc) as f32) as i32;
        let mut dash_x = graph_rect.x + 2 * sc;
        while dash_x + 4 * sc < graph_rect.x + graph_rect.w {
            ctx.fill_rect(
                HudRect {
                    x: dash_x,
                    y: ref_y,
                    w: 4 * sc,
                    h: sc,
                },
                [168, 148, 120, 220],
            );
            dash_x += 8 * sc;
        }
    }

    let samples = &tele.frametime_history_ms;
    let count = samples.len().clamp(1, SPARKLINE_LEN);
    let inner_w = (graph_rect.w - 4 * sc).max(1);
    let bar_w = (inner_w / count as i32).max(2);
    for (i, &ms) in samples.iter().rev().take(count).enumerate() {
        let rev_idx = count - 1 - i;
        let bx = graph_rect.x + 2 * sc + rev_idx as i32 * bar_w;
        if bx + bar_w > graph_rect.x + graph_rect.w - 2 * sc {
            continue;
        }
        let frac = (ms / max_ms).clamp(0.05, 1.0);
        let bh = (frac * (graph_rect.h - 6 * sc) as f32) as i32;
        let by = graph_rect.y + graph_rect.h - 2 * sc - bh;
        ctx.fill_rect(
            HudRect {
                x: bx,
                y: by,
                w: (bar_w - 1).max(1),
                h: bh,
            },
            COL_GRAPH_BAR,
        );
        ctx.fill_rect(
            HudRect {
                x: bx,
                y: by,
                w: (bar_w - 1).max(1),
                h: (2 * sc).min(bh),
            },
            COL_GRAPH_PEAK,
        );
    }
    y += graph_rect.h + 10 * sc;

    // VRAM Usage / Budget progress bar
    let vram_frac = if tele.vram_budget_mb > 1.0 {
        (tele.vram_used_mb / tele.vram_budget_mb).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let vram_pct = vram_frac * 100.0;
    let tgt_tag = match settings.vram_target.target_pct() {
        Some(p) => format!(" [Tgt:{p}%]"),
        None if settings.vram_pressure_mb > 0 => format!(" [+{}M]", settings.vram_pressure_mb),
        None => String::new(),
    };
    let vram_txt = format!(
        "VRAM: {:.0}/{:.0} MiB ({:.1}%){}",
        tele.vram_used_mb, tele.vram_budget_mb, vram_pct, tgt_tag
    );
    ctx.draw_text(tr.x + pad, y, sc, &vram_txt, COL_INK);
    y += 18 * sc;

    let vbar_rect = HudRect {
        x: tr.x + pad,
        y,
        w: tr.w - pad * 2,
        h: 15 * sc,
    };
    ctx.fill_rect(vbar_rect, COL_GRAPH_BG);
    ctx.stroke_rect(vbar_rect, sc, COL_BTN_BORDER);
    let vfill_w = ((vbar_rect.w - 2 * sc).max(0) as f64 * vram_frac) as i32;
    if vfill_w > 0 {
        let bar_col = if vram_frac > 0.88 {
            [185, 28, 28, 255]
        } else if vram_frac > 0.65 {
            COL_WARN
        } else {
            COL_PASS
        };
        ctx.fill_rect(
            HudRect {
                x: vbar_rect.x + sc,
                y: vbar_rect.y + sc,
                w: vfill_w,
                h: (vbar_rect.h - 2 * sc).max(1),
            },
            bar_col,
        );
    }
    y += vbar_rect.h + 8 * sc;

    // Streamed Chunks Resident / Evicted + Triangle Count / Indirect Batches
    let stream_line = format!(
        "Stream: {} Res / {} Evict ({:.0} MiB)",
        tele.streamed_chunks_resident, tele.streamed_chunks_evicted, tele.streamed_vram_mb
    );
    ctx.draw_text(tr.x + pad, y, sc, &stream_line, COL_INK);
    y += 18 * sc;

    let tris_str = if tele.triangles_per_frame >= 1_000_000 {
        format!("{:.2}M", tele.triangles_per_frame as f64 / 1_000_000.0)
    } else if tele.triangles_per_frame >= 1_000 {
        format!("{:.1}K", tele.triangles_per_frame as f64 / 1_000.0)
    } else {
        format!("{}", tele.triangles_per_frame)
    };
    let geom_line = format!(
        "Tris: {}/frm | Draws:{} ({} Indir)",
        tris_str, tele.draw_calls, tele.indirect_batches
    );
    ctx.draw_text(tr.x + pad, y, sc, &geom_line, COL_INK);
    y += 18 * sc;

    // Active CPU Workers / Total Cores + Audio / IOCP
    let sys_line = if tele.iocp_mb_per_sec > 0.1 {
        format!(
            "CPU: {}/{} Cores | IOCP: {:.1} MB/s",
            tele.cpu_active_workers, tele.cpu_total_cores, tele.iocp_mb_per_sec
        )
    } else {
        format!(
            "CPU: {}/{} Cores | Audio: {}v 48kHz",
            tele.cpu_active_workers, tele.cpu_total_cores, settings.audio_voices
        )
    };
    ctx.draw_text(tr.x + pad, y, sc, &sys_line, COL_INK_MUTED);
    y += 18 * sc;

    // Active mode summary line
    let rt_lbl = if settings.rt_supported {
        settings.rt_mode.label()
    } else {
        "N/A"
    };
    let mode_line = format!(
        "{} | {} {}% | RT:{}",
        settings.workload_preset.cli_name().to_ascii_uppercase(),
        settings.resolution.short_label(),
        settings.effective_scale_pct(),
        rt_lbl
    );
    ctx.draw_text(tr.x + pad, y, sc, &mode_line, COL_INK);
}

struct DrawCtx<'a> {
    w: i32,
    h: i32,
    buf: &'a mut [u8],
    blend_over_existing: bool,
    clip: Option<HudRect>,
}

impl<'a> DrawCtx<'a> {
    fn put_pixel(&mut self, x: i32, y: i32, col: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let idx = ((y * self.w + x) * 4) as usize;
        if self.blend_over_existing && col[3] < 255 {
            let a = col[3] as u32;
            let inv_a = 255 - a;
            self.buf[idx] = ((col[0] as u32 * a + self.buf[idx] as u32 * inv_a) / 255) as u8;
            self.buf[idx + 1] =
                ((col[1] as u32 * a + self.buf[idx + 1] as u32 * inv_a) / 255) as u8;
            self.buf[idx + 2] =
                ((col[2] as u32 * a + self.buf[idx + 2] as u32 * inv_a) / 255) as u8;
            self.buf[idx + 3] = 255;
        } else {
            self.buf[idx..idx + 4].copy_from_slice(&col);
        }
    }

    fn fill_rect(&mut self, r: HudRect, col: [u8; 4]) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        let (cx0, cy0, cx1, cy1) = match self.clip {
            Some(c) => (
                c.x.max(0),
                c.y.max(0),
                (c.x + c.w).min(self.w),
                (c.y + c.h).min(self.h),
            ),
            None => (0, 0, self.w, self.h),
        };
        let x0 = r.x.max(cx0);
        let y0 = r.y.max(cy0);
        let x1 = (r.x + r.w).min(cx1);
        let y1 = (r.y + r.h).min(cy1);
        for y in y0..y1 {
            for x in x0..x1 {
                self.put_pixel(x, y, col);
            }
        }
    }

    fn stroke_rect(&mut self, r: HudRect, thickness: i32, col: [u8; 4]) {
        let t = thickness.max(1);
        self.fill_rect(
            HudRect {
                x: r.x,
                y: r.y,
                w: r.w,
                h: t,
            },
            col,
        );
        self.fill_rect(
            HudRect {
                x: r.x,
                y: r.y + r.h - t,
                w: r.w,
                h: t,
            },
            col,
        );
        self.fill_rect(
            HudRect {
                x: r.x,
                y: r.y,
                w: t,
                h: r.h,
            },
            col,
        );
        self.fill_rect(
            HudRect {
                x: r.x + r.w - t,
                y: r.y,
                w: t,
                h: r.h,
            },
            col,
        );
    }

    fn draw_text(&mut self, x: i32, y: i32, scale: i32, text: &str, col: [u8; 4]) {
        let sc = scale.max(1);
        let adv = 9 * sc;
        let mut cx = x;
        for ch in text.chars() {
            let code = ch as u32;
            if (32..=126).contains(&code) {
                let glyph = &FONT_8X16[(code - 32) as usize];
                for (row_idx, &bits) in glyph.iter().enumerate() {
                    if bits == 0 {
                        continue;
                    }
                    for bit in 0..8 {
                        if (bits & (0x80 >> bit)) != 0 {
                            self.fill_rect(
                                HudRect {
                                    x: cx + bit * sc,
                                    y: y + (row_idx as i32) * sc,
                                    w: sc,
                                    h: sc,
                                },
                                col,
                            );
                        }
                    }
                }
            }
            cx += adv;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_layout_has_zero_panel_overlap_across_all_resolutions() {
        for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)] {
            let layout = compute_hud_layout(w, h);
            assert!(
                !layout.panel_rect.intersects(layout.telemetry_rect),
                "Panels overlapped at {w}x{h}"
            );
            assert!(
                layout.panel_rect.x >= 0 && layout.panel_rect.x + layout.panel_rect.w <= w as i32
            );
            assert!(
                layout.panel_rect.y >= 0 && layout.panel_rect.y + layout.panel_rect.h <= h as i32
            );
            assert_eq!(
                layout.rows.len(),
                HudItem::COUNT,
                "All 23 rows should fit cleanly without clipping at {w}x{h}"
            );
            assert!(
                !layout.header_rect.intersects(layout.footer_rect),
                "Header and footer overlapped at {w}x{h}"
            );
            for row in &layout.rows {
                assert!(
                    !row.row_rect.intersects(layout.header_rect),
                    "Row {} overlapped header at {w}x{h}",
                    row.item
                );
                assert!(
                    !row.row_rect.intersects(layout.footer_rect),
                    "Row {} overlapped footer at {w}x{h}",
                    row.item
                );
                assert!(
                    row.row_rect.y >= layout.viewport_rect.y
                        && row.row_rect.y + row.row_rect.h
                            <= layout.viewport_rect.y + layout.viewport_rect.h,
                    "Row {} overflowed viewport at {w}x{h}",
                    row.item
                );
            }
            for pair in layout.rows.windows(2) {
                assert!(
                    !pair[0].row_rect.intersects(pair[1].row_rect),
                    "Rows overlapped at {w}x{h}"
                );
            }
        }
    }

    #[test]
    fn hud_short_viewport_scrolls_keeps_selection_visible_and_preserves_footer() {
        let mut hud = HudState::default();
        let mut settings = LabSettings::default();
        let tele = TelemetrySnapshot::default();

        // Short 1024x500 viewport cannot fit all 23 rows simultaneously; scrolling must engage
        let layout_top = compute_hud_layout_with_scroll(1024, 500, hud.scroll_offset, Some(0));
        assert!(layout_top.visible_rows < HudItem::COUNT);
        assert!(layout_top.can_scroll_down);
        assert!(!layout_top.can_scroll_up);
        for row in &layout_top.rows {
            assert!(!row.row_rect.intersects(layout_top.footer_rect));
            assert!(!row.row_rect.intersects(layout_top.header_rect));
        }

        // Navigate down to #19 AdaptiveVram (index 18) and verify it becomes visible and hit-testable
        hud.selected_idx = HudItem::AdaptiveVram as usize;
        hud.ensure_selected_visible(layout_top.visible_rows);
        let (rgba, layout_scrolled) = render_hud_overlay_rgba(1024, 500, &hud, &settings, &tele);
        assert_eq!(rgba.len(), 1024 * 500 * 4);
        assert!(layout_scrolled.can_scroll_up);
        let row19 = layout_scrolled
            .rows
            .iter()
            .find(|r| r.item == HudItem::AdaptiveVram as usize)
            .expect("Selected row #19 must be visible after scrolling");
        assert!(!row19.row_rect.intersects(layout_scrolled.footer_rect));
        let (consumed, act) = handle_hud_mouse_click(
            &layout_scrolled,
            &mut hud,
            &mut settings,
            row19.inc_rect.x + row19.inc_rect.w / 2,
            row19.inc_rect.y + row19.inc_rect.h / 2,
        );
        assert!(consumed);
        assert_eq!(act, HudAction::SettingChanged);
        assert_ne!(
            settings.vram_target,
            crate::lab::AdaptiveVramTarget::Off,
            "Clicking scrolled row #19 must mutate AdaptiveVram"
        );
    }

    #[test]
    fn hud_bitmap_font_glyphs_are_populated_and_render_cleanly() {
        for (idx, glyph) in FONT_8X16.iter().enumerate().skip(1) {
            let lit: u32 = glyph.iter().map(|b| b.count_ones()).sum();
            assert!(lit > 0, "Glyph index {idx} has zero lit pixels");
        }

        let settings = LabSettings::default();
        let tele = TelemetrySnapshot::default();
        let hud = HudState::default();
        let (rgba, layout) = render_hud_overlay_rgba(1280, 720, &hud, &settings, &tele);
        assert_eq!(rgba.len(), 1280 * 720 * 4);
        // Verify top-left panel and top-right telemetry regions have non-zero alpha while center stays clear
        let panel_px = ((layout.panel_rect.y + 10) * 1280 + layout.panel_rect.x + 10) as usize * 4;
        assert!(rgba[panel_px + 3] > 200);
        let center_px = (360 * 1280 + 720) * 4;
        assert_eq!(rgba[center_px + 3], 0);
    }

    #[test]
    fn hud_mouse_click_edits_settings_and_triggers_bursts() {
        let mut settings = LabSettings::default();
        let mut hud = HudState::default();
        let layout = compute_hud_layout(1920, 1080);

        // Click Resolution row increment arrow -> 1080p
        let res_inc = layout.rows[HudItem::Resolution as usize].inc_rect;
        let (consumed, act) = handle_hud_mouse_click(
            &layout,
            &mut hud,
            &mut settings,
            res_inc.x + res_inc.w / 2,
            res_inc.y + res_inc.h / 2,
        );
        assert!(consumed);
        assert_eq!(act, HudAction::SettingChanged);
        assert_eq!(settings.resolution, crate::lab::ResolutionPreset::Res1080p);

        // Click VEH burst button
        let veh_row = layout.rows[HudItem::BurstVeh as usize].row_rect;
        let (consumed, act) = handle_hud_mouse_click(
            &layout,
            &mut hud,
            &mut settings,
            veh_row.x + 20,
            veh_row.y + veh_row.h / 2,
        );
        assert!(consumed);
        assert_eq!(act, HudAction::FireVehBurst);

        // Click Vendor row -> consumed, no mutation
        let vendor_row = layout.rows[HudItem::VendorPlugins as usize].row_rect;
        let (consumed, act) = handle_hud_mouse_click(
            &layout,
            &mut hud,
            &mut settings,
            vendor_row.x + 20,
            vendor_row.y + vendor_row.h / 2,
        );
        assert!(consumed);
        assert_eq!(act, HudAction::None);
    }
}
