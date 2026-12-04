//! The on-screen overlay: text from glyph textures and a frame-time graph from stretched solid
//! textures, drawn through VIper's image layer ([`Game::show_image`]) in the UI's 1920x1080 space.
//!
//! Glyphs are made once (one tiny runtime texture per character and colour); after that, an
//! update only moves images around, so refreshing costs no texture uploads.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use viper::textures::{hash, ImageRect, RuntimeTexture, TextureDict};
use viper::{Error, Game, Result};

use crate::font;

/// Text and bar colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Color {
    White,
    Green,
    Yellow,
    Red,
    Grey,
}

impl Color {
    const ALL: [Color; 5] = [Color::White, Color::Green, Color::Yellow, Color::Red, Color::Grey];

    fn rgb(self) -> [u8; 3] {
        match self {
            Color::White => [240, 244, 250],
            Color::Green => [90, 230, 120],
            Color::Yellow => [250, 210, 70],
            Color::Red => [250, 80, 80],
            Color::Grey => [150, 156, 170],
        }
    }

    fn tag(self) -> char {
        match self {
            Color::White => 'w',
            Color::Green => 'g',
            Color::Yellow => 'y',
            Color::Red => 'r',
            Color::Grey => 'k',
        }
    }

    /// Characters drawn in this colour (white and grey have them all; others only numbers).
    fn charset(self) -> &'static str {
        match self {
            Color::White | Color::Grey => font::CHARSET,
            _ => "0123456789.%",
        }
    }
}

/// A text line: coloured segments.
pub type Line = Vec<(Color, String)>;

/// What the overlay shows this update.
pub struct Frame {
    pub lines: Vec<Line>,
    /// Frame times (ms) for the graph, oldest first, and the target frame time.
    pub graph: Option<(Vec<f32>, f32)>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Glyph(Color, char),
    Panel,
    Bar(Color),
    Line,
}

struct Tex {
    tex: RuntimeTexture,
    dict: Option<TextureDict>,
    name_hash: u32,
}

/// Layout, in UI pixels.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub bars: usize,
    pub graph_h: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Self { x: 18.0, y: 18.0, scale: 2.0, bars: 120, graph_h: 56.0 }
    }
}

/// Image ids: our own range, so other mods' images are untouched.
const ID_BASE: u32 = 0x7F50_0000;
/// Texture requests per draw call (the game refuses a burst of them).
const PER_CALL: usize = 6;
/// Times a refused texture is asked for again.
const TRIES: u8 = 40;

pub struct Overlay {
    gen: String,
    textures: BTreeMap<Key, Tex>,
    /// Textures still to ask for (the game takes only a few requests at a time), with tries left.
    pending: Vec<(Key, u8)>,
    /// Bumped on each re-upload, so a retried texture gets a new name.
    retries: u32,
    /// Ids shown by the last draw (to hide what this one doesn't use).
    shown: u32,
    created: bool,
    failed: bool,
    pub layout: Layout,
}

impl Overlay {
    pub fn new(now_ms: u64) -> Self {
        // A per-copy suffix, so a hot-reloaded copy never collides with the old copy's textures
        // while the game is still freeing them.
        let gen = alloc::format!("{:x}", now_ms & 0xFFFFF);
        Self { gen, textures: BTreeMap::new(), pending: Vec::new(), retries: 0, shown: 0, created: false, failed: false, layout: Layout::default() }
    }

    fn name(&self, k: Key) -> String {
        let base = match k {
            Key::Glyph(c, ch) => alloc::format!("vfps{}_{}{:02x}", self.gen, c.tag(), ch as u32),
            Key::Panel => alloc::format!("vfps{}_panel", self.gen),
            Key::Bar(c) => alloc::format!("vfps{}_bar{}", self.gen, c.tag()),
            Key::Line => alloc::format!("vfps{}_line", self.gen),
        };
        if self.retries == 0 { base } else { alloc::format!("{base}_{}", self.retries) }
    }

    fn pixels(k: Key) -> Option<(Vec<u8>, u32, u32)> {
        let sq = font::UPSCALE as u32;
        match k {
            Key::Glyph(c, ch) => font::rasterize(ch, c.rgb()).map(|p| (p, font::TEX_W, font::TEX_H)),
            Key::Bar(c) => {
                let [r, g, b] = c.rgb();
                Some((font::solid([r, g, b, 235]), sq, sq))
            }
            Key::Panel => Some((font::solid([8, 10, 16, 150]), sq, sq)),
            Key::Line => Some((font::solid([255, 255, 255, 90]), sq, sq)),
        }
    }

    /// Queues every texture the overlay uses (once).
    fn plan(&mut self) {
        if self.created {
            return;
        }
        self.created = true;
        // Panel, bars and white text first: the overlay is usable before the colours arrive.
        self.pending.push((Key::Panel, TRIES));
        self.pending.push((Key::Line, TRIES));
        for c in Color::ALL {
            self.pending.push((Key::Bar(c), TRIES));
        }
        for c in Color::ALL {
            for ch in c.charset().chars() {
                if font::glyph(ch).is_some() {
                    self.pending.push((Key::Glyph(c, ch), TRIES));
                }
            }
        }
    }

    /// Asks the game for a few queued textures; refused ones go to the back to try again later.
    fn create_some(&mut self, g: &Game<'_>) {
        let mut asked = 0;
        let mut retry = Vec::new();
        while asked < PER_CALL {
            let Some((k, tries)) = (if self.pending.is_empty() { None } else { Some(self.pending.remove(0)) }) else { break };
            asked += 1;
            let Some((px, w, h)) = Self::pixels(k) else { continue };
            let name = self.name(k);
            match g.create_texture(&name, w, h, &px) {
                Ok(tex) => {
                    self.textures.insert(k, Tex { tex, dict: None, name_hash: hash(&name) });
                }
                Err(e) if tries > 1 => {
                    let _ = e;
                    retry.push((k, tries - 1));
                }
                Err(e) => viper::log!("viper_fps: overlay texture {name} gave up: {e}"),
            }
        }
        self.pending.extend(retry);
    }

    /// Whether every texture is uploaded (caches the dictionaries).
    fn ready(&mut self, g: &Game<'_>) -> bool {
        let mut all = true;
        let mut failed = Vec::new();
        for (k, t) in self.textures.iter_mut() {
            if t.dict.is_none() {
                if t.tex.is_ready(g) {
                    t.dict = t.tex.dict(g);
                }
                if t.dict.is_none() {
                    if t.tex.failed(g) {
                        failed.push(*k);
                    } else {
                        all = false;
                    }
                }
            }
        }
        // Built but failed to upload: free it and ask again (under a fresh name).
        for k in failed {
            if let Some(t) = self.textures.remove(&k) {
                t.tex.release(g);
            }
            self.retries = self.retries.wrapping_add(1);
            self.pending.push((k, TRIES / 2));
            all = false;
        }
        all
    }

    /// Draws `frame`. Returns `Error::NotReady` until the textures are uploaded.
    pub fn draw(&mut self, g: &Game<'_>, frame: &Frame) -> Result<()> {
        if self.failed {
            return Err(Error::Refused("overlay textures unavailable"));
        }
        self.plan();
        if !self.pending.is_empty() {
            self.create_some(g);
        }
        // Draw as soon as the panel and white text are up; the rest fills in as it arrives.
        let base_ready = self.ready(g);
        let core_up = [Key::Panel, Key::Glyph(Color::White, '0')]
            .iter()
            .all(|k| self.textures.get(k).is_some_and(|t| t.dict.is_some()));
        if !core_up {
            if self.pending.is_empty() && base_ready && self.textures.is_empty() {
                self.failed = true;
                return Err(Error::Refused("the game took none of the overlay textures"));
            }
            return Err(Error::NotReady);
        }
        let lay = self.layout;
        let s = lay.scale.clamp(0.75, 6.0);
        let cw = font::CELL_W as f32 * s; // glyph image size
        let ch = font::CELL_H as f32 * s;
        let adv = (font::CELL_W as f32 - 1.0) * s; // outlines overlap
        let line_h = ch + 2.0 * s;
        let pad = 4.0 * s;

        let mut images: Vec<(Key, ImageRect)> = Vec::new();

        // Text.
        let mut width: f32 = 0.0;
        let mut y = lay.y + pad;
        for line in &frame.lines {
            let mut x = lay.x + pad;
            for (color, text) in line {
                for c in text.chars() {
                    if c != ' ' {
                        let up = c.to_ascii_uppercase();
                        let has = |k: &Key| self.textures.get(k).is_some_and(|t| t.dict.is_some());
                        let key = if has(&Key::Glyph(*color, up)) {
                            Key::Glyph(*color, up)
                        } else {
                            Key::Glyph(Color::White, up)
                        };
                        if self.textures.contains_key(&key) {
                            images.push((key, ImageRect { x, y, width: cw, height: ch }));
                        }
                    }
                    x += adv;
                }
            }
            width = width.max(x - lay.x);
            y += line_h;
        }

        // Graph.
        if let Some((frames, target_ms)) = &frame.graph {
            let gh = lay.graph_h * s / 2.0;
            let bar_w = (1.5 * s).max(1.0);
            let gy = y + s;
            let full = (target_ms * 2.5).max(1.0); // graph spans 0 .. 2.5x the target frame time
            let n = lay.bars.min(frames.len());
            let gw = lay.bars as f32 * bar_w;
            width = width.max(gw + pad);
            for (i, &ms) in frames[frames.len() - n..].iter().enumerate() {
                let h = (ms / full).clamp(0.02, 1.0) * gh;
                let color = if ms <= target_ms * 1.1 {
                    Color::Green
                } else if ms <= target_ms * 2.0 {
                    Color::Yellow
                } else {
                    Color::Red
                };
                let x = lay.x + pad + (lay.bars - n + i) as f32 * bar_w;
                images.push((Key::Bar(color), ImageRect { x, y: gy + gh - h, width: bar_w, height: h }));
            }
            // Target line.
            let ty = gy + gh - (target_ms / full) * gh;
            images.push((Key::Line, ImageRect { x: lay.x + pad, y: ty, width: gw, height: s.max(1.0) }));
            y = gy + gh + s;
        }

        // Panel behind everything (drawn first: lower id).
        let panel = ImageRect { x: lay.x, y: lay.y, width: width + pad, height: y - lay.y + pad };
        images.insert(0, (Key::Panel, panel));

        let mut id = ID_BASE;
        for (k, r) in images {
            let Some(t) = self.textures.get(&k) else { continue };
            if t.dict.is_none() {
                continue;
            }
            let Some(d) = t.dict else { continue };
            g.show_image(id, d, t.name_hash, r)?;
            id += 1;
        }
        let used = id - ID_BASE;
        for stale in used..self.shown {
            g.hide_image(ID_BASE + stale);
        }
        self.shown = used;
        Ok(())
    }

    /// Takes the overlay off screen (textures stay for the next show).
    pub fn hide(&mut self, g: &Game<'_>) {
        for i in 0..self.shown {
            g.hide_image(ID_BASE + i);
        }
        self.shown = 0;
    }

    /// Hides it and frees every texture.
    pub fn release(&mut self, g: &Game<'_>) {
        self.hide(g);
        for (_, t) in core::mem::take(&mut self.textures) {
            t.tex.release(g);
        }
        self.pending.clear();
        self.created = false;
    }
}
