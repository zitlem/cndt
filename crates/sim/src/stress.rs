// SPDX-License-Identifier: AGPL-3.0-or-later
//! Linear static stress (decision 0081): the part as a grid of identical
//! brick elements (8 nodes with incompatible bending modes, so beams bend
//! properly), solved by conjugate gradients without forming the matrix.
//! Millimetres, newtons, megapascals.

use cndt_geom::TriangleMesh;

/// What the part is made of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Elastic {
    /// Young's modulus, MPa.
    pub modulus: f64,
    /// Poisson's ratio.
    pub poisson: f64,
}

/// What holds and pushes the part, by face number of its mesh.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Case {
    /// Faces held still.
    pub fixed: Vec<u32>,
    /// Faces and the total force on each, newtons.
    pub loads: Vec<(u32, [f64; 3])>,
}

/// The answer.
#[derive(Debug, Clone, PartialEq)]
pub struct StressResult {
    /// The largest von Mises stress at a node, MPa.
    pub von_mises: f64,
    /// Where it is.
    pub at: [f64; 3],
    /// The largest movement, mm.
    pub displacement: f64,
    /// Elements used.
    pub elements: usize,
    /// Their size.
    pub cell: [f64; 3],
}

/// The most elements.
const MOST: usize = 60_000;

/// Corners of the brick, as signs of its local coordinates.
const CORNERS: [[f64; 3]; 8] = [
    [-1.0, -1.0, -1.0],
    [1.0, -1.0, -1.0],
    [1.0, 1.0, -1.0],
    [-1.0, 1.0, -1.0],
    [-1.0, -1.0, 1.0],
    [1.0, -1.0, 1.0],
    [1.0, 1.0, 1.0],
    [-1.0, 1.0, 1.0],
];

/// Strain (xx, yy, zz, xy, yz, zx) from 24 nodal and 9 internal movements at
/// a local point.
fn strain_matrix(size: [f64; 3], at: [f64; 3]) -> [[f64; 33]; 6] {
    let mut b = [[0.0; 33]; 6];
    let mut put = |column: usize, axis: usize, d: [f64; 3]| {
        // A movement along `axis` whose gradient is `d`.
        let rows: [(usize, usize); 3] = match axis {
            0 => [(0, 0), (3, 1), (5, 2)],
            1 => [(3, 0), (1, 1), (4, 2)],
            _ => [(5, 0), (4, 1), (2, 2)],
        };
        for (row, direction) in rows {
            b[row][column] = d[direction];
        }
    };
    for (node, corner) in CORNERS.iter().enumerate() {
        let part = |i: usize| (1.0 + corner[i] * at[i]) / 2.0;
        let d = [0, 1, 2].map(|i| corner[i] / size[i] * part((i + 1) % 3) * part((i + 2) % 3));
        for axis in 0..3 {
            put(3 * node + axis, axis, d);
        }
    }
    for mode in 0..3 {
        // The shape 1 - x², for each of the three movements.
        let mut d = [0.0; 3];
        d[mode] = -4.0 * at[mode] / size[mode];
        for axis in 0..3 {
            put(24 + 3 * mode + axis, axis, d);
        }
    }
    b
}

/// Stress from strain.
fn material_matrix(m: Elastic) -> [[f64; 6]; 6] {
    let (e, v) = (m.modulus, m.poisson);
    let l = e * v / ((1.0 + v) * (1.0 - 2.0 * v));
    let g = e / (2.0 * (1.0 + v));
    let mut d = [[0.0; 6]; 6];
    for (i, row) in d.iter_mut().enumerate() {
        for (j, value) in row.iter_mut().enumerate() {
            if i < 3 && j < 3 {
                *value = l + if i == j { 2.0 * g } else { 0.0 };
            } else if i == j {
                *value = g;
            }
        }
    }
    d
}

struct Element {
    /// 24 × 24, with the internal movements taken out.
    stiffness: [[f64; 24]; 24],
    /// The internal movements from the nodal ones, 9 × 24.
    internal: [[f64; 24]; 9],
}

fn element(size: [f64; 3], d: &[[f64; 6]; 6]) -> Element {
    let mut k = [[0.0; 33]; 33];
    let g = 1.0 / 3.0_f64.sqrt();
    let volume = size[0] * size[1] * size[2] / 8.0;
    for point in CORNERS {
        let b = strain_matrix(size, point.map(|c| c * g));
        for i in 0..33 {
            let mut db = [0.0; 6];
            for (r, value) in db.iter_mut().enumerate() {
                *value = (0..6).map(|s| d[r][s] * b[s][i]).sum();
            }
            for j in 0..33 {
                k[i][j] += (0..6).map(|r| db[r] * b[r][j]).sum::<f64>() * volume;
            }
        }
    }
    // Gauss-Jordan on the internal block gives -Kaa⁻¹ Kau.
    let mut rows = [[0.0; 33]; 9];
    for (i, row) in rows.iter_mut().enumerate() {
        row[..9].copy_from_slice(&k[24 + i][24..]);
        row[9..].copy_from_slice(&k[24 + i][..24]);
    }
    for p in 0..9 {
        let scale = rows[p][p];
        for value in &mut rows[p] {
            *value /= scale;
        }
        let pivot = rows[p];
        for (i, row) in rows.iter_mut().enumerate() {
            if i != p {
                let f = row[p];
                for (value, q) in row.iter_mut().zip(pivot) {
                    *value -= f * q;
                }
            }
        }
    }
    let mut internal = [[0.0; 24]; 9];
    for i in 0..9 {
        for j in 0..24 {
            internal[i][j] = -rows[i][9 + j];
        }
    }
    let mut stiffness = [[0.0; 24]; 24];
    for i in 0..24 {
        for j in 0..24 {
            stiffness[i][j] = k[i][j] + (0..9).map(|a| k[i][24 + a] * internal[a][j]).sum::<f64>();
        }
    }
    Element {
        stiffness,
        internal,
    }
}

/// Squared distance from a point to a triangle.
fn distance2(p: [f64; 3], t: &[[f64; 3]; 3]) -> f64 {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let [a, b, c] = *t;
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d00, d01, d11) = (dot(ab, ab), dot(ab, ac), dot(ac, ac));
    let (d20, d21) = (dot(ap, ab), dot(ap, ac));
    let denom = d00 * d11 - d01 * d01;
    if denom > 1e-18 {
        let v = (d11 * d20 - d01 * d21) / denom;
        let w = (d00 * d21 - d01 * d20) / denom;
        if v >= 0.0 && w >= 0.0 && v + w <= 1.0 {
            let q = [0, 1, 2].map(|i| a[i] + ab[i] * v + ac[i] * w);
            return dot(sub(p, q), sub(p, q));
        }
    }
    [(a, b), (b, c), (c, a)]
        .iter()
        .map(|&(s, e)| {
            let d = sub(e, s);
            let along = (dot(sub(p, s), d) / dot(d, d).max(1e-18)).clamp(0.0, 1.0);
            let q = [0, 1, 2].map(|i| s[i] + d[i] * along);
            dot(sub(p, q), sub(p, q))
        })
        .fold(f64::INFINITY, f64::min)
}

/// Solves a case. `cell` is the element size wanted, mm; `None` chooses one.
///
/// # Errors
///
/// A reason when the case cannot be solved, or `cancel` says stop.
#[allow(clippy::too_many_lines)]
pub fn solve(
    mesh: &TriangleMesh,
    material: Elastic,
    case: &Case,
    cell: Option<f64>,
    cancel: &dyn Fn() -> bool,
) -> Result<StressResult, String> {
    if case.fixed.is_empty() {
        return Err(String::from("hold at least one face still"));
    }
    if case.loads.iter().all(|(_, f)| f.iter().all(|v| *v == 0.0)) {
        return Err(String::from("there is no force"));
    }
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for p in mesh.positions.chunks(3) {
        for (axis, v) in p.iter().enumerate().take(3) {
            low[axis] = low[axis].min(f64::from(*v));
            high[axis] = high[axis].max(f64::from(*v));
        }
    }
    let span = [0, 1, 2].map(|a| high[a] - low[a]);
    if !span.iter().all(|s| s.is_finite() && *s > 0.0) {
        return Err(String::from("there is no solid"));
    }
    let wanted = cell.unwrap_or_else(|| (span[0] * span[1] * span[2] / 8000.0).cbrt());
    if !(wanted.is_finite() && wanted > 0.0) {
        return Err(String::from("the element size must be more than zero"));
    }
    let count = span.map(|s| ((s / wanted).round() as usize).max(2));
    if count.iter().product::<usize>() > MOST {
        return Err(format!(
            "that element size gives more than {MOST} elements; use a larger one"
        ));
    }
    let size = [0, 1, 2].map(|a| span[a] / count[a] as f64);
    let solid = crate::tilted::inside(mesh, low, size, count);
    let across = [count[0] + 1, count[1] + 1, count[2] + 1];
    let node = |i: usize, j: usize, k: usize| (k * across[1] + j) * across[0] + i;
    let mut elements: Vec<([usize; 3], [usize; 8])> = Vec::new();
    for k in 0..count[2] {
        for j in 0..count[1] {
            for i in 0..count[0] {
                if solid[(k * count[1] + j) * count[0] + i] {
                    let corners = CORNERS.map(|c| {
                        let up = |v: f64| usize::from(v > 0.0);
                        node(i + up(c[0]), j + up(c[1]), k + up(c[2]))
                    });
                    elements.push(([i, j, k], corners));
                }
            }
        }
    }
    if elements.is_empty() {
        return Err(String::from("the elements are too large for this part"));
    }
    let nodes: usize = across.iter().product();
    let mut used = vec![false; nodes];
    for (_, corners) in &elements {
        for &n in corners {
            used[n] = true;
        }
    }
    let place = |n: usize| {
        let i = [
            n % across[0],
            n / across[0] % across[1],
            n / (across[0] * across[1]),
        ];
        [0, 1, 2].map(|a| low[a] + i[a] as f64 * size[a])
    };

    // The nodes on a face: within three quarters of an element of it.
    let reach = 0.75 * size.iter().copied().fold(0.0, f64::max);
    let on_face = |face: u32| -> Result<Vec<bool>, String> {
        let mut on = vec![false; nodes];
        let mut found = false;
        for (t, _) in mesh
            .triangle_faces
            .iter()
            .enumerate()
            .filter(|(_, f)| **f == face)
        {
            let mut corners = [[0.0; 3]; 3];
            for (k, corner) in corners.iter_mut().enumerate() {
                let v = mesh.indices.get(3 * t + k).copied().unwrap_or(0) as usize;
                for (a, value) in corner.iter_mut().enumerate() {
                    *value = f64::from(mesh.positions.get(3 * v + a).copied().unwrap_or(0.0));
                }
            }
            let index = |a: usize, v: f64| {
                (((v - low[a]) / size[a]).round().max(0.0) as usize).min(count[a])
            };
            let range = [0, 1, 2].map(|a| {
                let lo = corners.iter().map(|c| c[a]).fold(f64::INFINITY, f64::min);
                let hi = corners
                    .iter()
                    .map(|c| c[a])
                    .fold(f64::NEG_INFINITY, f64::max);
                index(a, lo - reach)..=index(a, hi + reach)
            });
            for k in range[2].clone() {
                for j in range[1].clone() {
                    for i in range[0].clone() {
                        let n = node(i, j, k);
                        if used[n] && !on[n] && distance2(place(n), &corners) <= reach * reach {
                            on[n] = true;
                            found = true;
                        }
                    }
                }
            }
        }
        if found {
            Ok(on)
        } else {
            Err(format!(
                "face {face} has no elements against it; use smaller ones"
            ))
        }
    };

    let mut held = vec![false; 3 * nodes];
    for &face in &case.fixed {
        for (n, on) in on_face(face)?.iter().enumerate() {
            if *on {
                held[3 * n..3 * n + 3].fill(true);
            }
        }
    }
    let mut force = vec![0.0; 3 * nodes];
    // The sides of elements with nothing beyond them.
    let filled = |i: usize, j: usize, k: usize| solid[(k * count[1] + j) * count[0] + i];
    for &(face, total) in &case.loads {
        let on = on_face(face)?;
        let mut weight = vec![0.0; nodes];
        for &([i, j, k], corners) in &elements {
            let here = [i, j, k];
            for axis in 0..3 {
                for side in [-1.0, 1.0] {
                    let mut next = here;
                    let open = if side < 0.0 {
                        here[axis] == 0 || {
                            next[axis] -= 1;
                            !filled(next[0], next[1], next[2])
                        }
                    } else {
                        here[axis] + 1 == count[axis] || {
                            next[axis] += 1;
                            !filled(next[0], next[1], next[2])
                        }
                    };
                    if !open {
                        continue;
                    }
                    let quad: Vec<usize> = CORNERS
                        .iter()
                        .zip(corners)
                        .filter(|(c, _)| c[axis] * side > 0.0)
                        .map(|(_, n)| n)
                        .collect();
                    if quad.iter().all(|&n| on[n]) {
                        let area = size[(axis + 1) % 3] * size[(axis + 2) % 3];
                        for n in quad {
                            weight[n] += area / 4.0;
                        }
                    }
                }
            }
        }
        if weight.iter().all(|w| *w == 0.0) {
            for (w, on) in weight.iter_mut().zip(&on) {
                *w = f64::from(u8::from(*on));
            }
        }
        let sum: f64 = weight.iter().sum();
        for (n, w) in weight.iter().enumerate() {
            for a in 0..3 {
                force[3 * n + a] += total[a] * w / sum;
            }
        }
    }

    let d = material_matrix(material);
    let brick = element(size, &d);
    let apply = |x: &[f64], out: &mut [f64]| {
        out.fill(0.0);
        for (_, corners) in &elements {
            let mut local = [0.0; 24];
            for (c, &n) in corners.iter().enumerate() {
                local[3 * c..3 * c + 3].copy_from_slice(&x[3 * n..3 * n + 3]);
            }
            for (c, &n) in corners.iter().enumerate() {
                for a in 0..3 {
                    let row = &brick.stiffness[3 * c + a];
                    out[3 * n + a] += row.iter().zip(&local).map(|(k, u)| k * u).sum::<f64>();
                }
            }
        }
        for (value, held) in out.iter_mut().zip(&held) {
            if *held {
                *value = 0.0;
            }
        }
    };
    let mut diagonal = vec![0.0; 3 * nodes];
    for (_, corners) in &elements {
        for (c, &n) in corners.iter().enumerate() {
            for a in 0..3 {
                diagonal[3 * n + a] += brick.stiffness[3 * c + a][3 * c + a];
            }
        }
    }
    for (i, h) in held.iter().enumerate() {
        if *h {
            force[i] = 0.0;
        }
    }
    let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    let condition = |r: &[f64]| -> Vec<f64> {
        r.iter()
            .zip(&diagonal)
            .map(|(r, d)| if *d > 0.0 { r / d } else { 0.0 })
            .collect()
    };
    let mut u = vec![0.0; 3 * nodes];
    let mut r = force.clone();
    let mut z = condition(&r);
    let mut p = z.clone();
    let mut rz = dot(&r, &z);
    let goal = dot(&force, &force).sqrt() * 1e-7;
    let mut q = vec![0.0; 3 * nodes];
    let mut done = goal == 0.0;
    for _ in 0..40_000 {
        if done {
            break;
        }
        if cancel() {
            return Err(String::from("cancelled"));
        }
        apply(&p, &mut q);
        let step = rz / dot(&p, &q);
        if !step.is_finite() {
            break;
        }
        for i in 0..u.len() {
            u[i] += step * p[i];
            r[i] -= step * q[i];
        }
        done = dot(&r, &r).sqrt() <= goal;
        z = condition(&r);
        let next = dot(&r, &z);
        let turn = next / rz;
        rz = next;
        for i in 0..p.len() {
            p[i] = z[i] + turn * p[i];
        }
    }
    if !done {
        return Err(String::from(
            "no solution: is every piece of the part held still?",
        ));
    }

    // Stress at each element's corners, averaged where elements meet.
    let mut stress = vec![[0.0; 6]; nodes];
    let mut shared = vec![0_u32; nodes];
    let corner_b: Vec<_> = CORNERS.iter().map(|c| strain_matrix(size, *c)).collect();
    for (_, corners) in &elements {
        let mut local = [0.0; 33];
        for (c, &n) in corners.iter().enumerate() {
            local[3 * c..3 * c + 3].copy_from_slice(&u[3 * n..3 * n + 3]);
        }
        for a in 0..9 {
            local[24 + a] = (0..24).map(|j| brick.internal[a][j] * local[j]).sum();
        }
        for (b, &n) in corner_b.iter().zip(corners) {
            let strain: [f64; 6] =
                std::array::from_fn(|r| b[r].iter().zip(&local).map(|(b, u)| b * u).sum());
            for i in 0..6 {
                stress[n][i] += (0..6).map(|j| d[i][j] * strain[j]).sum::<f64>();
            }
            shared[n] += 1;
        }
    }
    let mut result = StressResult {
        von_mises: 0.0,
        at: [0.0; 3],
        displacement: 0.0,
        elements: elements.len(),
        cell: size,
    };
    for n in 0..nodes {
        if shared[n] == 0 {
            continue;
        }
        let [xx, yy, zz, xy, yz, zx] = stress[n].map(|s| s / f64::from(shared[n]));
        let mises = (((xx - yy).powi(2) + (yy - zz).powi(2) + (zz - xx).powi(2)) / 2.0
            + 3.0 * (xy * xy + yz * yz + zx * zx))
            .sqrt();
        if mises > result.von_mises {
            result.von_mises = mises;
            result.at = place(n);
        }
        let moved = u[3 * n..3 * n + 3]
            .iter()
            .map(|v| v * v)
            .sum::<f64>()
            .sqrt();
        result.displacement = result.displacement.max(moved);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A box as triangles, faces numbered −X, +X, −Y, +Y, −Z, +Z.
    fn bar(l: f64, w: f64, h: f64) -> TriangleMesh {
        let p = |i: usize| {
            [
                if i & 1 == 0 { 0.0 } else { l as f32 },
                if i & 2 == 0 { 0.0 } else { w as f32 },
                if i & 4 == 0 { 0.0 } else { h as f32 },
            ]
        };
        let faces: [[u32; 4]; 6] = [
            [0, 2, 6, 4],
            [1, 3, 7, 5],
            [0, 1, 5, 4],
            [2, 3, 7, 6],
            [0, 1, 3, 2],
            [4, 5, 7, 6],
        ];
        TriangleMesh {
            positions: (0..8).flat_map(p).collect(),
            indices: faces
                .iter()
                .flat_map(|f| [f[0], f[1], f[2], f[0], f[2], f[3]])
                .collect(),
            triangle_faces: (0..6).flat_map(|f| [f, f]).collect(),
            face_count: 6,
        }
    }

    const STEEL: Elastic = Elastic {
        modulus: 200_000.0,
        poisson: 0.3,
    };

    fn run(mesh: &TriangleMesh, force: [f64; 3], cell: f64) -> StressResult {
        let case = Case {
            fixed: vec![0],
            loads: vec![(1, force)],
        };
        solve(mesh, STEEL, &case, Some(cell), &|| false).unwrap()
    }

    #[test]
    fn a_bar_pulled_stretches_by_pl_over_ae() {
        // 100 × 10 × 10 mm, 10 kN: 100 MPa and 0.05 mm.
        let r = run(&bar(100.0, 10.0, 10.0), [10_000.0, 0.0, 0.0], 5.0);
        assert!((r.displacement - 0.05).abs() < 0.001, "{r:?}");
        // The held end cannot narrow, which raises the stress there a little.
        assert!((100.0..130.0).contains(&r.von_mises), "{r:?}");
    }

    #[test]
    fn a_cantilever_bends_as_beam_theory_says() {
        // 100 long, 10 × 10, 100 N down: PL³/3EI = 0.2 mm, plus shear
        // PL/(5/6 AG) = 0.0016; Mc/I = 60 MPa at the root.
        for cell in [5.0, 2.5] {
            let r = run(&bar(100.0, 10.0, 10.0), [0.0, 0.0, -100.0], cell);
            assert!((r.displacement - 0.2016).abs() < 0.006, "{cell}: {r:?}");
            assert!((50.0..85.0).contains(&r.von_mises), "{cell}: {r:?}");
            assert!(r.at[0] < 10.0, "{cell}: the root: {r:?}");
        }
    }
}
