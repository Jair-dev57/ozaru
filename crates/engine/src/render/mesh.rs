//! Mesh shadings (ISO 32000-2, sections 8.7.4.5.5 to 8.7.4.5.8): free-form and
//! lattice triangle meshes (types 4 and 5) and Coons and tensor-product patch
//! meshes (types 6 and 7), read from their stream, cut into triangles and
//! painted with their colors interpolated.

use super::blend::BlendMode;
use super::canvas::{Clip, Pixmap};
use super::raster::{IRect, Mask};
use crate::content::Matrix;

/// The most triangles and patches a shading may have.
const MAX_ITEMS: usize = 1 << 20;

/// A vertex: where it is, and its color, as red, green and blue from 0 to
/// 255, or the input of the shading's function in the first value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub x: f64,
    pub y: f64,
    pub value: [f64; 3],
}

/// A patch: its 16 control points, row by row as `p[i][j]` with `i` along u
/// and `j` along v, and the colors of its corners (u, v) = (0, 0), (0, 1),
/// (1, 1) and (1, 0).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Patch {
    pub points: [[(f64, f64); 4]; 4],
    pub colors: [[f64; 3]; 4],
}

/// The triangles and patches of a mesh, in the order they are painted.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mesh {
    pub triangles: Vec<[Vertex; 3]>,
    pub patches: Vec<Patch>,
}

// Reads bits, most significant first.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn read(&mut self, count: u32) -> Option<u64> {
        if count == 0 || count > 32 {
            return if count == 0 { Some(0) } else { None };
        }
        let mut value = 0u64;
        for _ in 0..count {
            let byte = *self.data.get(self.at / 8)?;
            value = value << 1 | u64::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(value)
    }

    fn align(&mut self) {
        self.at = self.at.div_ceil(8) * 8;
    }
}

/// How the data of a mesh is packed (Table 84 and those after it).
pub struct Layout {
    pub kind: i64,
    pub bits_per_flag: u32,
    pub bits_per_coordinate: u32,
    pub bits_per_component: u32,
    /// `[xmin xmax ymin ymax c1min c1max ...]`.
    pub decode: Vec<f64>,
    /// How many color values a vertex has: 1 with a function.
    pub values: usize,
    /// For type 5.
    pub vertices_per_row: usize,
}

struct Reader<'a, 'l> {
    bits: Bits<'a>,
    layout: &'l Layout,
    to_rgb: &'l dyn Fn(&[f64]) -> [f64; 3],
}

impl Reader<'_, '_> {
    fn sample(&mut self, bits: u32, min: f64, max: f64) -> Option<f64> {
        let raw = self.bits.read(bits)? as f64;
        let top = ((1u64 << bits) - 1) as f64;
        Some(min + raw * (max - min) / top)
    }

    fn point(&mut self) -> Option<(f64, f64)> {
        let d = &self.layout.decode;
        let b = self.layout.bits_per_coordinate;
        let x = self.sample(b, d[0], d[1])?;
        let y = self.sample(b, d[2], d[3])?;
        Some((x, y))
    }

    fn color(&mut self) -> Option<[f64; 3]> {
        let mut values = Vec::with_capacity(self.layout.values);
        for i in 0..self.layout.values {
            let (min, max) = (self.layout.decode[4 + 2 * i], self.layout.decode[5 + 2 * i]);
            values.push(self.sample(self.layout.bits_per_component, min, max)?);
        }
        Some((self.to_rgb)(&values))
    }

    fn flag(&mut self) -> Option<u64> {
        self.bits.read(self.layout.bits_per_flag)
    }
}

/// Reads the mesh of `data`. `to_rgb` turns the color values of a vertex into
/// what it keeps: red, green and blue, or the input of the function. `None`
/// if the layout can't be read; data cut short gives the mesh before it.
pub fn read_mesh(
    data: &[u8],
    layout: &Layout,
    to_rgb: &dyn Fn(&[f64]) -> [f64; 3],
) -> Option<Mesh> {
    let bits_ok = |b: u32| matches!(b, 1 | 2 | 4 | 8 | 12 | 16 | 24 | 32);
    if !bits_ok(layout.bits_per_coordinate)
        || !bits_ok(layout.bits_per_component)
        || layout.decode.len() < 4 + 2 * layout.values
    {
        return None;
    }
    let mut reader = Reader {
        bits: Bits { data, at: 0 },
        layout,
        to_rgb,
    };
    let mut mesh = Mesh::default();
    match layout.kind {
        4 => {
            if !matches!(layout.bits_per_flag, 2 | 4 | 8) {
                return None;
            }
            // Each vertex starts on a byte, as each vertex of a lattice and
            // each patch do: so Poppler and Ghostscript read them (MuPDF
            // doesn't).
            let vertex = |reader: &mut Reader<'_, '_>| -> Option<(u64, Vertex)> {
                let flag = reader.flag()?;
                let (x, y) = reader.point()?;
                let value = reader.color()?;
                reader.bits.align();
                Some((flag, Vertex { x, y, value }))
            };
            let mut last: Option<[Vertex; 3]> = None;
            while mesh.triangles.len() < MAX_ITEMS {
                let Some((flag, v)) = vertex(&mut reader) else {
                    break;
                };
                let triangle = match (flag, last) {
                    (1, Some([_, b, c])) => [b, c, v],
                    (2, Some([a, _, c])) => [a, c, v],
                    _ => {
                        let Some((_, b)) = vertex(&mut reader) else {
                            break;
                        };
                        let Some((_, c)) = vertex(&mut reader) else {
                            break;
                        };
                        [v, b, c]
                    }
                };
                mesh.triangles.push(triangle);
                last = Some(triangle);
            }
        }
        5 => {
            let per_row = layout.vertices_per_row;
            if per_row < 2 {
                return None;
            }
            let mut rows: Vec<Vec<Vertex>> = Vec::new();
            'rows: while rows.len() * per_row < MAX_ITEMS {
                let mut row = Vec::with_capacity(per_row);
                for _ in 0..per_row {
                    let Some((x, y)) = reader.point() else {
                        break 'rows;
                    };
                    let Some(value) = reader.color() else {
                        break 'rows;
                    };
                    reader.bits.align();
                    row.push(Vertex { x, y, value });
                }
                rows.push(row);
            }
            for pair in rows.windows(2) {
                for i in 0..per_row - 1 {
                    let (a, b, c, d) = (pair[0][i], pair[0][i + 1], pair[1][i], pair[1][i + 1]);
                    mesh.triangles.push([a, b, c]);
                    mesh.triangles.push([b, d, c]);
                }
            }
        }
        6 | 7 => {
            if !matches!(layout.bits_per_flag, 2 | 4 | 8) {
                return None;
            }
            let tensor = layout.kind == 7;
            let mut previous: Option<Patch> = None;
            while mesh.patches.len() < MAX_ITEMS {
                let Some(flag) = reader.flag() else { break };
                // The points along the boundary, starting from (u, v) = (0, 0)
                // up the side u = 0, then on around, and the corner colors.
                let mut boundary = [(0.0, 0.0); 12];
                let mut corners = [[0.0; 3]; 4];
                let (start, colors_start) = match (flag, previous) {
                    (0, _) | (_, None) => (0, 0),
                    (f @ 1..=3, Some(p)) => {
                        let edge = edge_of(&p, f);
                        boundary[..4].copy_from_slice(&edge.0);
                        corners[0] = edge.1[0];
                        corners[1] = edge.1[1];
                        (4, 2)
                    }
                    _ => break,
                };
                let mut complete = true;
                for point in boundary.iter_mut().skip(start) {
                    match reader.point() {
                        Some(p) => *point = p,
                        None => complete = false,
                    }
                }
                let mut inner = [(0.0, 0.0); 4];
                if tensor && complete {
                    for point in &mut inner {
                        match reader.point() {
                            Some(p) => *point = p,
                            None => complete = false,
                        }
                    }
                }
                for color in corners.iter_mut().skip(colors_start) {
                    match reader.color() {
                        Some(c) => *color = c,
                        None => complete = false,
                    }
                }
                if !complete {
                    break;
                }
                // Each patch starts on a byte.
                reader.bits.align();
                let patch = make_patch(&boundary, tensor.then_some(&inner), corners);
                mesh.patches.push(patch);
                previous = Some(patch);
            }
        }
        _ => return None,
    }
    Some(mesh)
}

// The edge a patch shares with the one after it, for flags 1 to 3: its four
// points, in the order the next patch starts with, and its two colors.
fn edge_of(p: &Patch, flag: u64) -> ([(f64, f64); 4], [[f64; 3]; 2]) {
    let q = &p.points;
    match flag {
        1 => (
            [q[0][3], q[1][3], q[2][3], q[3][3]],
            [p.colors[1], p.colors[2]],
        ),
        2 => (
            [q[3][3], q[3][2], q[3][1], q[3][0]],
            [p.colors[2], p.colors[3]],
        ),
        _ => (
            [q[3][0], q[2][0], q[1][0], q[0][0]],
            [p.colors[3], p.colors[0]],
        ),
    }
}

// A patch from its 12 boundary points (p00, p01, p02, p03, p13, p23, p33,
// p32, p31, p30, p20, p10), its 4 inner ones (p11, p12, p22, p21) for a tensor
// patch, and its corner colors (c00, c03, c33, c30).
fn make_patch(
    b: &[(f64, f64); 12],
    inner: Option<&[(f64, f64); 4]>,
    colors: [[f64; 3]; 4],
) -> Patch {
    let mut p = [[(0.0, 0.0); 4]; 4];
    p[0] = [b[0], b[1], b[2], b[3]];
    p[1][3] = b[4];
    p[2][3] = b[5];
    p[3] = [b[9], b[8], b[7], b[6]];
    p[2][0] = b[10];
    p[1][0] = b[11];
    match inner {
        Some(i) => {
            p[1][1] = i[0];
            p[1][2] = i[1];
            p[2][2] = i[2];
            p[2][1] = i[3];
        }
        None => {
            // The inner points of a Coons patch as a tensor patch (8.7.4.5.8).
            let f = |w: [(f64, (f64, f64)); 10]| {
                let (x, y) = w
                    .iter()
                    .fold((0.0, 0.0), |(x, y), (k, (px, py))| (x + k * px, y + k * py));
                (x / 9.0, y / 9.0)
            };
            let q = p;
            p[1][1] = f([
                (-4.0, q[0][0]),
                (6.0, q[0][1]),
                (6.0, q[1][0]),
                (-2.0, q[0][3]),
                (-2.0, q[3][0]),
                (3.0, q[3][1]),
                (3.0, q[1][3]),
                (-1.0, q[3][3]),
                (0.0, q[0][0]),
                (0.0, q[0][0]),
            ]);
            p[1][2] = f([
                (-4.0, q[0][3]),
                (6.0, q[0][2]),
                (6.0, q[1][3]),
                (-2.0, q[0][0]),
                (-2.0, q[3][3]),
                (3.0, q[3][2]),
                (3.0, q[1][0]),
                (-1.0, q[3][0]),
                (0.0, q[0][0]),
                (0.0, q[0][0]),
            ]);
            p[2][2] = f([
                (-4.0, q[3][3]),
                (6.0, q[3][2]),
                (6.0, q[2][3]),
                (-2.0, q[3][0]),
                (-2.0, q[0][3]),
                (3.0, q[2][0]),
                (3.0, q[0][2]),
                (-1.0, q[0][0]),
                (0.0, q[0][0]),
                (0.0, q[0][0]),
            ]);
            p[2][1] = f([
                (-4.0, q[3][0]),
                (6.0, q[3][1]),
                (6.0, q[2][0]),
                (-2.0, q[3][3]),
                (-2.0, q[0][0]),
                (3.0, q[0][1]),
                (3.0, q[2][3]),
                (-1.0, q[0][3]),
                (0.0, q[0][0]),
                (0.0, q[0][0]),
            ]);
        }
    }
    Patch { points: p, colors }
}

fn bernstein(t: f64) -> [f64; 4] {
    let s = 1.0 - t;
    [s * s * s, 3.0 * t * s * s, 3.0 * t * t * s, t * t * t]
}

impl Patch {
    fn point(&self, u: f64, v: f64) -> (f64, f64) {
        let (bu, bv) = (bernstein(u), bernstein(v));
        let mut x = 0.0;
        let mut y = 0.0;
        for (row, wu) in self.points.iter().zip(bu) {
            for (point, wv) in row.iter().zip(bv) {
                x += wu * wv * point.0;
                y += wu * wv * point.1;
            }
        }
        (x, y)
    }

    fn color(&self, u: f64, v: f64) -> [f64; 3] {
        let [c00, c03, c33, c30] = self.colors;
        std::array::from_fn(|k| {
            (1.0 - u) * (1.0 - v) * c00[k]
                + (1.0 - u) * v * c03[k]
                + u * v * c33[k]
                + u * (1.0 - v) * c30[k]
        })
    }
}

/// Paints `mesh` where `mask` covers (the whole clip if `None`), inside
/// `clip`: `to_device` maps the shading's space to pixels, and `color` turns
/// an interpolated value into the color painted.
#[allow(clippy::too_many_arguments)]
pub fn paint_mesh(
    pixmap: &mut Pixmap,
    clip: &Clip,
    mask: Option<&Mask>,
    mesh: &Mesh,
    to_device: &Matrix,
    opacity: u8,
    mode: BlendMode,
    color: &dyn Fn([f64; 3]) -> [u8; 3],
) {
    let area: IRect = match mask {
        Some(mask) => mask.rect,
        None => clip.rect,
    }
    .intersect(&clip.rect)
    .intersect(&pixmap.rect());
    if area.is_empty() {
        return;
    }
    let (w, h) = (area.width(), area.height());
    // The color of each pixel the mesh touches.
    let mut painted: Vec<Option<[u8; 3]>> = vec![None; w * h];
    let mut triangle = |t: [Vertex; 3]| {
        let device = t.map(|v| {
            let (x, y) = to_device.apply(v.x, v.y);
            (x, y, v.value)
        });
        fill_triangle(&device, &area, &mut painted, w, color);
    };
    for &t in &mesh.triangles {
        triangle(t);
    }
    for patch in &mesh.patches {
        // Cut finer where the patch is larger on the page.
        let size = patch
            .points
            .iter()
            .flatten()
            .map(|&(x, y)| to_device.apply(x, y))
            .fold(
                (
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                ),
                |b, (x, y)| (b.0.min(x), b.1.max(x), b.2.min(y), b.3.max(y)),
            );
        let extent = (size.1 - size.0).max(size.3 - size.2);
        if !extent.is_finite() {
            continue;
        }
        let n = ((extent / 6.0).ceil() as usize).clamp(2, 64);
        let mut grid = Vec::with_capacity((n + 1) * (n + 1));
        for j in 0..=n {
            for i in 0..=n {
                let (u, v) = (i as f64 / n as f64, j as f64 / n as f64);
                let (x, y) = patch.point(u, v);
                grid.push(Vertex {
                    x,
                    y,
                    value: patch.color(u, v),
                });
            }
        }
        for j in 0..n {
            for i in 0..n {
                let at = |i: usize, j: usize| grid[j * (n + 1) + i];
                triangle([at(i, j), at(i + 1, j), at(i, j + 1)]);
                triangle([at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
    }
    for y in 0..h {
        for x in 0..w {
            let Some(rgb) = painted[y * w + x] else {
                continue;
            };
            let (px, py) = (area.x0 + x as i32, area.y0 + y as i32);
            let coverage = mask.map_or(255, |m| m.at(px, py));
            if coverage == 0 {
                continue;
            }
            let alpha = (u32::from(coverage) * u32::from(opacity) / 255) as u8;
            pixmap.blend_with(px, py, rgb, alpha, clip, mode);
        }
    }
}

// Paints every pixel the triangle touches, as PostScript fills, and as
// Poppler and Ghostscript paint meshes, with the values of its corners
// interpolated at the pixel's center (held inside the triangle).
fn fill_triangle(
    t: &[(f64, f64, [f64; 3]); 3],
    area: &IRect,
    painted: &mut [Option<[u8; 3]>],
    width: usize,
    color: &dyn Fn([f64; 3]) -> [u8; 3],
) {
    let [(x0, y0, c0), (x1, y1, c1), (x2, y2, c2)] = *t;
    let det = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
    if det.abs() < 1e-9 || !det.is_finite() {
        return;
    }
    let min_x = (x0.min(x1).min(x2).floor() as i32).max(area.x0);
    let max_x = (x0.max(x1).max(x2).floor() as i32 + 1).min(area.x1);
    let min_y = (y0.min(y1).min(y2).floor() as i32).max(area.y0);
    let max_y = (y0.max(y1).max(y2).floor() as i32 + 1).min(area.y1);
    let weights = |cx: f64, cy: f64| {
        let a = ((x1 - cx) * (y2 - cy) - (x2 - cx) * (y1 - cy)) / det;
        let b = ((x2 - cx) * (y0 - cy) - (x0 - cx) * (y2 - cy)) / det;
        (a, b, 1.0 - a - b)
    };
    // How far a weight can change from the center of a pixel to its farthest
    // corner: the pixel touches the triangle if no weight is below minus that.
    let reach = |dx: f64, dy: f64| 0.5 * (dx.abs() + dy.abs()) / det.abs();
    let (ra, rb) = (reach(y1 - y2, x2 - x1), reach(y2 - y0, x0 - x2));
    let rc = reach(y0 - y1, x1 - x0);
    for py in min_y..max_y {
        for px in min_x..max_x {
            let (fx, fy) = (f64::from(px), f64::from(py));
            let (a, b, c) = weights(fx + 0.5, fy + 0.5);
            if a < -ra - 1e-9 || b < -rb - 1e-9 || c < -rc - 1e-9 {
                continue;
            }
            // The color at the center, held to the triangle's corners.
            let (a, b, c) = weights(fx + 0.5, fy + 0.5);
            let (a, b, c) = (a.clamp(0.0, 1.0), b.clamp(0.0, 1.0), c.clamp(0.0, 1.0));
            let sum = (a + b + c).max(1e-12);
            let value = std::array::from_fn(|k| (a * c0[k] + b * c1[k] + c * c2[k]) / sum);
            let at = (py - area.y0) as usize * width + (px - area.x0) as usize;
            painted[at] = Some(color(value));
        }
    }
}
