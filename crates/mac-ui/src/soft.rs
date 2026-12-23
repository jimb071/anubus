//! egui drawn without a GPU: a small software rasteriser that paints egui's
//! triangles (alpha-blended, textured) straight into 0x00RRGGBB pixels, as
//! softbuffer presents them. Windows, macOS and Linux (X11 and Wayland) show
//! the same pixels; no GTK, no graphics driver needed.

use egui::epaint::{ImageDelta, Primitive};
use egui::{ClippedPrimitive, Color32, TextureId};
use std::collections::HashMap;

/// An egui texture as pixels.
pub struct Texture {
    w: usize,
    h: usize,
    px: Vec<Color32>,
}

/// egui's textures by ID.
pub type Textures = HashMap<TextureId, Texture>;

/// Rasterise the triangles from egui with alpha blending onto 0x00RRGGBB pixels.
fn paint(
    textures: &HashMap<TextureId, Texture>,
    prims: &[ClippedPrimitive],
    ppp: f32,
    buf: &mut [u32],
    w: u32,
    h: u32,
) {
    for p in prims {
        let Primitive::Mesh(mesh) = &p.primitive else {
            continue;
        };
        let Some(tex) = textures.get(&mesh.texture_id) else {
            continue;
        };
        let clip = (
            (p.clip_rect.min.x * ppp).floor().max(0.0) as i32,
            (p.clip_rect.min.y * ppp).floor().max(0.0) as i32,
            ((p.clip_rect.max.x * ppp).ceil() as i32).min(w as i32),
            ((p.clip_rect.max.y * ppp).ceil() as i32).min(h as i32),
        );
        for t in mesh.indices.as_chunks::<3>().0 {
            let v = [
                mesh.vertices[t[0] as usize],
                mesh.vertices[t[1] as usize],
                mesh.vertices[t[2] as usize],
            ];
            triangle(tex, &v, ppp, clip, buf, w);
        }
    }
}

fn triangle(
    tex: &Texture,
    v: &[egui::epaint::Vertex; 3],
    ppp: f32,
    clip: (i32, i32, i32, i32),
    buf: &mut [u32],
    w: u32,
) {
    let p = |i: usize| (v[i].pos.x * ppp, v[i].pos.y * ppp);
    let (p0, p1, p2) = (p(0), p(1), p(2));
    let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p2.0 - p0.0) * (p1.1 - p0.1);
    if area.abs() < 1e-6 {
        return;
    }
    let min_x = (p0.0.min(p1.0).min(p2.0).floor() as i32).max(clip.0);
    let max_x = (p0.0.max(p1.0).max(p2.0).ceil() as i32).min(clip.2);
    let min_y = (p0.1.min(p1.1).min(p2.1).floor() as i32).max(clip.1);
    let max_y = (p0.1.max(p1.1).max(p2.1).ceil() as i32).min(clip.3);
    let cols: [[u8; 4]; 3] = [
        v[0].color.to_array(),
        v[1].color.to_array(),
        v[2].color.to_array(),
    ];
    for y in min_y..max_y {
        for x in min_x..max_x {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = ((p1.0 - fx) * (p2.1 - fy) - (p2.0 - fx) * (p1.1 - fy)) / area;
            let w1 = ((p2.0 - fx) * (p0.1 - fy) - (p0.0 - fx) * (p2.1 - fy)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < -0.0001 || w1 < -0.0001 || w2 < -0.0001 {
                continue;
            }
            let u = w0 * v[0].uv.x + w1 * v[1].uv.x + w2 * v[2].uv.x;
            let vv = w0 * v[0].uv.y + w1 * v[1].uv.y + w2 * v[2].uv.y;
            let tx = ((u * tex.w as f32) as usize).min(tex.w - 1);
            let ty = ((vv * tex.h as f32) as usize).min(tex.h - 1);
            let texel = tex.px[ty * tex.w + tx].to_array();
            let mix = |k: usize| {
                (w0 * f32::from(cols[0][k])
                    + w1 * f32::from(cols[1][k])
                    + w2 * f32::from(cols[2][k])) as u32
            };
            // Premultiplied colour times premultiplied texel.
            let m = |c: u32, t: u8| c * u32::from(t) / 255;
            let (sr, sg, sb, sa) = (
                m(mix(0), texel[0]),
                m(mix(1), texel[1]),
                m(mix(2), texel[2]),
                m(mix(3), texel[3]),
            );
            let dst = &mut buf[(y as u32 * w + x as u32) as usize];
            let (dr, dg, db) = ((*dst >> 16) & 255, (*dst >> 8) & 255, *dst & 255);
            let inv = 255 - sa.min(255);
            let r = (sr + dr * inv / 255).min(255);
            let g = (sg + dg * inv / 255).min(255);
            let b = (sb + db * inv / 255).min(255);
            *dst = r << 16 | g << 8 | b;
        }
    }
}

fn set_texture(textures: &mut HashMap<TextureId, Texture>, id: TextureId, delta: &ImageDelta) {
    let egui::ImageData::Color(img) = &delta.image;
    let [iw, ih] = img.size;
    match delta.pos {
        None => {
            textures.insert(
                id,
                Texture {
                    w: iw,
                    h: ih,
                    px: img.pixels.clone(),
                },
            );
        }
        Some([x0, y0]) => {
            if let Some(t) = textures.get_mut(&id) {
                for y in 0..ih {
                    for x in 0..iw {
                        if let Some(d) = t.px.get_mut((y0 + y) * t.w + x0 + x) {
                            *d = img.pixels[y * iw + x];
                        }
                    }
                }
            }
        }
    }
}

/// Run one egui frame and paint it into `buf`; returns what the platform should do.
pub fn render(
    ctx: &egui::Context,
    raw: egui::RawInput,
    textures: &mut HashMap<TextureId, Texture>,
    buf: &mut [u32],
    size: (u32, u32),
    build: impl FnMut(&mut egui::Ui),
) -> egui::PlatformOutput {
    render_layers(ctx, raw, textures, &mut [buf], size, build).0
}

/// Like [`render`], painting the same triangles into every buffer of `bufs`
/// (the GPU path paints once over black and once over white to recover each
/// pixel's alpha), and returning the pixel box `[x0, y0, x1, y1)` all of it
/// touched (`None` when nothing was drawn).
pub fn render_layers(
    ctx: &egui::Context,
    raw: egui::RawInput,
    textures: &mut HashMap<TextureId, Texture>,
    bufs: &mut [&mut [u32]],
    size: (u32, u32),
    build: impl FnMut(&mut egui::Ui),
) -> (egui::PlatformOutput, Option<[u32; 4]>) {
    let mut out = ctx.run_ui(raw, build);
    for (id, deltas) in &out.textures_delta.set {
        for delta in deltas {
            set_texture(textures, *id, delta);
        }
    }
    for id in &out.textures_delta.free {
        textures.remove(id);
    }
    // The deltas are applied; egui insists they are cleared before dropping.
    out.textures_delta.clear();
    let prims = ctx.tessellate(std::mem::take(&mut out.shapes), out.pixels_per_point);
    for buf in bufs.iter_mut() {
        paint(textures, &prims, out.pixels_per_point, buf, size.0, size.1);
    }
    let bounds = prim_bounds(&prims, out.pixels_per_point, size);
    (std::mem::take(&mut out.platform_output), bounds)
}

/// The pixel box `[x0, y0, x1, y1)` covered by the meshes (clipped, with a
/// two-pixel margin for anti-aliased edges).
fn prim_bounds(prims: &[ClippedPrimitive], ppp: f32, size: (u32, u32)) -> Option<[u32; 4]> {
    let mut b: Option<[f32; 4]> = None;
    for p in prims {
        let Primitive::Mesh(mesh) = &p.primitive else {
            continue;
        };
        for v in &mesh.vertices {
            let (x, y) = (v.pos.x * ppp, v.pos.y * ppp);
            let r = b.get_or_insert([x, y, x, y]);
            r[0] = r[0].min(x);
            r[1] = r[1].min(y);
            r[2] = r[2].max(x);
            r[3] = r[3].max(y);
        }
    }
    let [x0, y0, x1, y1] = b?;
    let lo = |v: f32, max: u32| (v.floor() - 2.0).clamp(0.0, max as f32) as u32;
    let hi = |v: f32, max: u32| (v.ceil() + 2.0).clamp(0.0, max as f32) as u32;
    let r = [
        lo(x0, size.0),
        lo(y0, size.1),
        hi(x1, size.0),
        hi(y1, size.1),
    ];
    (r[2] > r[0] && r[3] > r[1]).then_some(r)
}
