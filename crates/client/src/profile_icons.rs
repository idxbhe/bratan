//! One profile icon lookup per window, shared by every row that represents a profile.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bratan_proto::model::Rect;
use bratan_server::profile::Profile;
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;

use crate::atlas::GlyphAtlas;
use crate::font::FontStack;
use crate::gpu::Gpu;
use crate::grid::Quad;
use crate::paint::{Painter, text_width};
use crate::profiles::{BuiltinIcon, builtin_icon};

impl BuiltinIcon {
    pub fn png(self) -> &'static [u8] {
        macro_rules! png {
            ($name:literal) => {
                include_bytes!(concat!("../../../assets/profile-icons/", $name, ".png"))
            };
        }
        match self {
            Self::AlmaLinux => png!("almalinux"),
            Self::Alpine => png!("alpine"),
            Self::Arch => png!("arch"),
            Self::CentOs => png!("centos"),
            Self::Cmd => png!("cmd"),
            Self::Cygwin => png!("cygwin"),
            Self::Debian => png!("debian"),
            Self::Docker => png!("docker"),
            Self::GitBash => png!("git-bash"),
            Self::Kali => png!("kali"),
            Self::Kubuntu => png!("kubuntu"),
            Self::Linux => png!("linux"),
            Self::LinuxMint => png!("linux-mint"),
            Self::NixOs => png!("nixos"),
            Self::OpenSuse => png!("opensuse"),
            Self::PowerShell7 => png!("powershell-7"),
            Self::RaspberryPi => png!("raspberry-pi"),
            Self::RedHat => png!("red-hat"),
            Self::Ssh => png!("ssh"),
            Self::Ubuntu => png!("ubuntu"),
            Self::WindowsPowerShell => png!("windows-powershell"),
        }
    }
}

type Texture = (ID3D11ShaderResourceView, (u32, u32));
pub type IconQuad = (ID3D11ShaderResourceView, Quad);

enum Source {
    Glyph(String),
    Image {
        file: Option<PathBuf>,
        fallback: Option<BuiltinIcon>,
    },
}

impl Source {
    fn for_profile(p: &Profile) -> Self {
        let icon = p.icon.as_deref().map(str::trim).filter(|s| !s.is_empty());
        if let Some(glyph) = icon.filter(|s| s.chars().count() <= 2) {
            return Self::Glyph(glyph.to_owned());
        }
        Self::Image {
            file: icon.and_then(|i| bratan_config::wt::resolve_icon(i, None)),
            fallback: builtin_icon(p),
        }
    }
}

/// Cache successes and failures by source, independently of profile name and DPI.
#[derive(Default)]
pub struct ProfileIcons {
    profiles: HashMap<String, Source>,
    builtins: HashMap<BuiltinIcon, Option<Texture>>,
    files: HashMap<PathBuf, Option<Texture>>,
}

impl ProfileIcons {
    pub fn new(profiles: &[Profile]) -> Self {
        let mut icons = Self::default();
        icons.reload(profiles);
        icons
    }

    pub fn reload(&mut self, profiles: &[Profile]) {
        self.profiles = profiles
            .iter()
            .map(|p| (p.name.clone(), Source::for_profile(p)))
            .collect();
        // The same path may now contain a different or repaired image.
        self.files.clear();
    }

    /// Draw a glyph or tile into the text batch, or queue a full-colour texture
    /// for the same layer. The caller supplies a slot in physical pixels.
    #[allow(clippy::too_many_arguments, reason = "a profile row's drawing inputs")]
    pub fn paint(
        &mut self,
        p: &mut Painter,
        images: &mut Vec<IconQuad>,
        gpu: &Gpu,
        atlas: &mut GlyphAtlas,
        fonts: &FontStack,
        name: &str,
        slot: Rect,
        fg: (u8, u8, u8),
    ) {
        let side = slot.w.min(slot.h);
        if side <= 0 {
            return;
        }
        let ty = slot.y + (slot.h - fonts.metrics().h as i32) / 2;
        match self.profiles.get(name) {
            Some(Source::Glyph(glyph)) => {
                let x = slot.x + (slot.w - text_width(fonts, glyph)) / 2;
                p.text(gpu, atlas, fonts, x, ty, glyph, fg, 1.0);
                return;
            }
            Some(Source::Image { file, fallback }) => {
                let custom = file.as_ref().and_then(|path| {
                    self.files
                        .entry(path.clone())
                        .or_insert_with(|| load_file(gpu, path))
                        .as_ref()
                });
                let image = custom.or_else(|| {
                    let icon = (*fallback)?;
                    self.builtins
                        .entry(icon)
                        .or_insert_with(|| upload(gpu, icon.png()))
                        .as_ref()
                });
                if let Some((srv, size)) = image {
                    images.push((srv.clone(), image_quad(slot, *size)));
                    return;
                }
            }
            None => {}
        }
        let (letter, color) = letter_tile(name);
        let tile = Rect {
            x: slot.x + (slot.w - side) / 2,
            y: slot.y + (slot.h - side) / 2,
            w: side,
            h: side,
        };
        p.rect(tile, color, 1.0);
        p.icon(
            gpu,
            atlas,
            fonts,
            tile,
            &letter.to_string(),
            (255, 255, 255),
            1.0,
        );
    }
}

fn load_file(gpu: &Gpu, path: &Path) -> Option<Texture> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 1 << 20 {
        return None;
    }
    upload(gpu, &std::fs::read(path).ok()?)
}

fn upload(gpu: &Gpu, bytes: &[u8]) -> Option<Texture> {
    let (w, h, rgba) = decode_icon(bytes)?;
    Some((crate::images::texture(gpu, w, h, &rgba).ok()?, (w, h)))
}

fn image_quad(slot: Rect, (w, h): (u32, u32)) -> Quad {
    let scale = (slot.w as f32 / w as f32).min(slot.h as f32 / h as f32);
    let (width, height) = (w as f32 * scale, h as f32 * scale);
    Quad {
        pos: [
            slot.x as f32 + (slot.w as f32 - width) / 2.0,
            slot.y as f32 + (slot.h as f32 - height) / 2.0,
        ],
        size: [width, height],
        uv: [0.0, 0.0, 1.0, 1.0],
        color: [1.0; 4],
        kind: crate::images::KIND_IMAGE,
    }
}

/// The stand-in icon for a profile without a drawable one: its name's first letter or digit, on a
/// colour picked from the name so it stays the same from run to run.
pub fn letter_tile(name: &str) -> (char, (u8, u8, u8)) {
    const COLORS: [(u8, u8, u8); 8] = [
        (0x3b, 0x82, 0xf6),
        (0x10, 0xb9, 0x81),
        (0xf5, 0x9e, 0x0b),
        (0xef, 0x44, 0x44),
        (0x8b, 0x5c, 0xf6),
        (0x06, 0xb6, 0xd4),
        (0xec, 0x48, 0x99),
        (0x84, 0xcc, 0x16),
    ];
    let letter = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map_or('?', |c| c.to_uppercase().next().unwrap_or(c));
    // FNV-1a: stable across runs, unlike std's hasher.
    let h = name.bytes().fold(0x811c_9dc5u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    (letter, COLORS[h as usize % COLORS.len()])
}

/// A profile icon's PNG bytes as RGBA8, or `None` for an invalid or oversized image.
pub fn decode_icon(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = d.read_info().ok()?;
    // Icons are small; a huge header is not worth the allocation.
    if r.info().width > 1024 || r.info().height > 1024 {
        return None;
    }
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let px = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => px
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None, // EXPAND turns palettes into RGB(A)
    };
    Some((info.width, info.height, rgba))
}
