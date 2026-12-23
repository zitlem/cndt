// SPDX-License-Identifier: AGPL-3.0-or-later
//! 3D work: surfacing, roughing, waterline and pencil passes.

use super::*;

/// Default spacing of surfacing passes, as a fraction of the cutter, and the
/// widest allowed.
pub(super) const SURFACE_STEPOVER: f64 = 0.1;
pub(super) const SURFACE_STEPOVER_MOST: f64 = 0.25;
/// The most a surfacing level takes, as a fraction of the cutter.
pub(super) const SURFACE_DEPTH_PER_PASS: f64 = 0.25;
/// The spacing of the part's sampled heights, in millimetres, and the most
/// samples.
pub(super) const SURFACE_SAMPLE: f64 = 0.1;
pub(super) const SURFACE_SAMPLES_MOST: usize = 1_500_000;

/// Default spacing of roughing passes and the widest allowed, as fractions
/// of the cutter; the default and largest level; the material left on the
/// part; and how steeply a pass ramps into a level.
pub(super) const ROUGH_STEPOVER: f64 = 0.4;
pub(super) const ROUGH_STEPOVER_MOST: f64 = 0.75;
pub(super) const ROUGH_DEPTH_PER_PASS: f64 = 0.5;
pub(super) const ROUGH_ALLOWANCE: f64 = 0.5;
pub(super) const ROUGH_RAMP_DEGREES: f64 = 5.0;
/// The shortest stretch roughing ramps into; shorter ones are left.
pub(super) const ROUGH_SHORTEST: f64 = 0.5;

/// What a roughing operation adds to surfacing's choices.
pub(super) struct Rough {
    pub(super) stepdown: Option<f64>,
    pub(super) allowance: Option<f64>,
}

/// The moves of a ramp from `above` down onto the start of `run`, going to
/// and fro along it, as the legs between its turns.
pub(super) fn ramp_legs(run: &[[f64; 2]], above: f64) -> Vec<Vec<[f64; 2]>> {
    let slope = ROUGH_RAMP_DEGREES.to_radians().tan();
    let mut legs: Vec<Vec<[f64; 2]>> = Vec::new();
    let Some(&[x, z]) = run.first() else {
        return legs;
    };
    let mut height = above + 0.2;
    let mut last = [x, z.max(height)];
    let mut forward = true;
    let mut i = 0_usize;
    let mut leg = vec![last];
    // Back at the start with the ramp below the run there: done.
    while run.len() > 1 && !(i == 0 && height <= z) {
        if forward && i + 1 == run.len() || !forward && i == 0 {
            forward = !forward;
            legs.push(std::mem::replace(&mut leg, vec![last]));
        }
        i = if forward { i + 1 } else { i - 1 };
        let Some(&[x, z]) = run.get(i) else { break };
        height -= (x - last[0]).abs() * slope;
        last = [x, z.max(height)];
        leg.push(last);
    }
    legs.push(leg);
    legs
}

/// [`surface::simplify`] for a stretch running either way along X.
pub(super) fn simplified(run: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let forward = run
        .first()
        .zip(run.last())
        .is_none_or(|(a, b)| a[0] <= b[0]);
    if forward {
        surface::simplify(run)
    } else {
        let mut ordered = run.to_vec();
        ordered.reverse();
        let mut kept = surface::simplify(&ordered);
        kept.reverse();
        kept
    }
}

/// The part's heights as a setup sees them, on a grid over its box and past
/// it by the cutter's reach.
pub(super) struct Sampled {
    pub(super) field: surface::Field,
    /// The first grid point.
    pub(super) origin: [f64; 2],
    pub(super) step: [f64; 2],
    /// The lowest and highest heights of the part.
    pub(super) floor: f64,
    pub(super) high: f64,
    /// Whether the part lies under each grid point.
    pub(super) part: Vec<bool>,
}

pub(super) fn sample_part(
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    r: f64,
    allowance: f64,
) -> Result<Sampled, CamError> {
    let bad = |reason: String| CamError::Contour(reason);
    let body = rebuilt.body.as_ref().ok_or(CamError::NoPart)?;
    // The part's box as the program sees it.
    let bounds = kernel
        .properties(body)
        .map_err(|e| bad(e.to_string()))?
        .bounds;
    let (lo, hi) = (bounds.min, bounds.max);
    let corners = [
        setup.program_point(Point3::new(lo.x, lo.y, lo.z)),
        setup.program_point(Point3::new(hi.x, hi.y, hi.z)),
        setup.program_point(Point3::new(lo.x, hi.y, lo.z)),
        setup.program_point(Point3::new(hi.x, lo.y, hi.z)),
    ];
    let span = |f: fn(&Point3) -> f64| {
        corners
            .iter()
            .map(f)
            .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)))
    };
    let ((x0, x1), (y0, y1)) = (span(|p| p.x), span(|p| p.y));
    let spacing = SURFACE_SAMPLE.min(r / 20.0);
    let count = |width: f64| (width / spacing).ceil() as usize + 1;
    let thin = count(x1 - x0) < 2 || count(y1 - y0) < 2;
    // Past the box by the cutter's reach and a little, the part's sides too.
    let past = r + allowance + 3.0 * spacing;
    let inner = ((x0, x1), (y0, y1));
    let ((x0, x1), (y0, y1)) = ((x0 - past, x1 + past), (y0 - past, y1 + past));
    let (nx, ny) = (count(x1 - x0), count(y1 - y0));
    if thin || nx.saturating_mul(ny) > SURFACE_SAMPLES_MOST {
        return Err(bad(String::from(
            "the part is too large or too thin to surface with this cutter",
        )));
    }
    let step = [(x1 - x0) / (nx - 1) as f64, (y1 - y0) / (ny - 1) as f64];
    let at_x = |i: usize| x0 + step[0] * i as f64;
    let at_y = |j: usize| y0 + step[1] * j as f64;
    // Sample just inside the part's box, where its walls still count. A ray
    // exactly on its outline only grazes the top edge, and finds it or not by
    // whether the part has been drawn.
    let inward = |v: f64, lo: f64, hi: f64| v.clamp(lo + 1e-4, hi - 1e-4);
    let points: Vec<[f64; 2]> = (0..ny)
        .flat_map(|j| (0..nx).map(move |i| (i, j)))
        .map(|(i, j)| {
            let p = setup.model_point(Point3::new(
                inward(at_x(i), inner.0.0, inner.0.1),
                inward(at_y(j), inner.1.0, inner.1.1),
                0.0,
            ));
            [p.x, p.y]
        })
        .collect();
    let over: Vec<bool> = (0..ny)
        .flat_map(|j| (0..nx).map(move |i| (i, j)))
        .map(|(i, j)| {
            let ((a, b), (c, d)) = inner;
            let (x, y) = (at_x(i), at_y(j));
            x >= a - 1e-9 && x <= b + 1e-9 && y >= c - 1e-9 && y <= d + 1e-9
        })
        .collect();
    // Asking the kernel is the slow part: only where the part can be.
    let asked: Vec<[f64; 2]> = points
        .iter()
        .zip(&over)
        .filter_map(|(p, &over)| over.then_some(*p))
        .collect();
    let mut hits = kernel
        .heights(body, &asked, setup.facing() > 0.0)
        .map_err(|e| bad(e.to_string()))?
        .into_iter();
    let heights: Vec<Option<f64>> = points
        .iter()
        .zip(&over)
        .map(|([x, y], &over)| {
            let hit = if over { hits.next().flatten() } else { None };
            hit.map(|z| setup.program_point(Point3::new(*x, *y, z)).z)
        })
        .collect();
    let (floor, high) = heights
        .iter()
        .flatten()
        .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    if high < floor {
        return Err(bad(String::from("the part cannot be seen from this side")));
    }
    let field = surface::Field {
        nx,
        ny,
        step,
        z: heights.iter().map(|h| h.unwrap_or(floor)).collect(),
    };
    Ok(Sampled {
        field,
        origin: [x0, y0],
        step,
        floor,
        high,
        part: heights.iter().map(Option::is_some).collect(),
    })
}

/// The ball end mill an operation names, or the library's largest or, for
/// pencil passes, its smallest.
pub(super) fn ball_mill(
    library: &ToolLibrary,
    tool: Option<u32>,
    smallest: bool,
) -> Result<(u32, &Tool), CamError> {
    let ball = |t: &Tool| t.kind == ToolKind::BallMill;
    match tool {
        Some(n) => library
            .tools
            .get(&n)
            .filter(|t| ball(t))
            .map(|t| (n, t))
            .ok_or_else(|| CamError::Contour(format!("tool {n} is not a ball end mill"))),
        None => library
            .tools
            .iter()
            .filter(|(_, t)| ball(t))
            .max_by(|a, b| {
                let size = a.1.diameter.total_cmp(&b.1.diameter);
                let size = if smallest { size.reverse() } else { size };
                size.then(b.0.cmp(a.0))
            })
            .map(|(n, t)| (*n, t))
            .ok_or_else(|| CamError::NoTool(String::from("ball end mill"))),
    }
}

/// Whether 3D roughing or surfacing is already in the program.
pub(super) fn cleared_in_3d(operations: &[Operation]) -> bool {
    operations
        .iter()
        .any(|o| o.name.starts_with("Rough ") || o.name.starts_with("Surface "))
}

/// Level lines (`stepdown` given) or inside corners (none) with a ball end
/// mill, over a part an earlier operation has cleared (decision 0054).
#[allow(clippy::too_many_arguments)]
pub(super) fn trace_op(
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    library: &ToolLibrary,
    tool: Option<u32>,
    stepdown: Option<Option<f64>>,
    raw_top: Option<f64>,
    cleared: bool,
) -> Result<Operation, CamError> {
    let bad = |reason: String| CamError::Contour(reason);
    let name = if stepdown.is_some() {
        "waterline"
    } else {
        "pencil passes"
    };
    if !cleared {
        return Err(bad(format!(
            "{name} need the stock cleared first: put 3D roughing or surfacing before them"
        )));
    }
    let (number, cutter) = ball_mill(library, tool, stepdown.is_none())?;
    let r = cutter.diameter / 2.0;
    let level_step = match stepdown {
        Some(given) => {
            let most = cutter.diameter * SURFACE_STEPOVER_MOST;
            let v = given.unwrap_or(cutter.diameter * SURFACE_STEPOVER);
            if !(v.is_finite() && v >= 0.05 && v <= most) {
                return Err(bad(format!(
                    "the depth between levels must be from 0.05 to {} mm, not {v}",
                    round3(most)
                )));
            }
            Some(v)
        }
        None => None,
    };
    let Sampled {
        field,
        origin,
        floor,
        high,
        part,
        ..
    } = sample_part(rebuilt, kernel, setup, r, 0.0)?;
    let (footprint, tops) = (field.footprint(r), field.tops(r));
    let drops: Vec<f64> = (0..field.ny)
        .flat_map(|j| (0..field.nx).map(move |i| (i, j)))
        .map(|(i, j)| field.drop(i, j, &footprint, tops.at(i, j)))
        .collect();
    let up = |v: f64| (v * 1000.0 - 1e-6).ceil() / 1000.0;
    let top = raw_top.unwrap_or(0.0).max(high).max(0.0);
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let paths: Vec<Vec<[f64; 3]>> = if let Some(step) = level_step {
        let count = ((high - floor) / step).ceil() as usize;
        let mut paths = Vec::new();
        let mut moves = 0_usize;
        for k in 1..=count {
            // The last level is a hair above the lowest floor, so the walls
            // standing on it are traced to their foot.
            let level = (high - step * k as f64).max(floor + 0.001);
            for line in field.waterline(&drops, level, r) {
                moves += line.len();
                paths.push(line.iter().map(|p| [p[0], p[1], level]).collect());
            }
            if moves > 200_000 {
                return Err(bad(String::from(
                    "this would take over 200000 moves: use a larger depth between levels",
                )));
            }
        }
        paths
    } else {
        field.pencil(&drops, &part, r)
    };
    if paths.is_empty() {
        return Err(bad(format!("there is nothing for {name} to follow")));
    }
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    for path in paths {
        let at = |p: &[f64; 3], z: f64| {
            Point3::new(round3(origin[0] + p[0]), round3(origin[1] + p[1]), z)
        };
        let Some(first) = path.first() else { continue };
        steps.push(Step::Move(Move::Rapid {
            to: at(first, safe),
        }));
        steps.push(Step::Move(Move::Rapid {
            to: at(first, round3(top + 0.5)),
        }));
        steps.push(Step::Move(Move::Linear {
            to: at(first, up(first[2])),
            feed: cutter.feed / 2.0,
        }));
        for p in path.iter().skip(1) {
            steps.push(Step::Move(Move::Linear {
                to: at(p, up(p[2])),
                feed: cutter.feed,
            }));
        }
        if let Some(last) = path.last() {
            steps.push(Step::Move(Move::Rapid { to: at(last, safe) }));
        }
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: match level_step {
            Some(v) => format!("Waterline {} mm levels", round3(v)),
            None => String::from("Pencil passes"),
        },
        steps,
    })
}

/// Parallel passes along X over the part's box, level by level, so that no
/// pass takes more than a level from the stock above the part: with a ball
/// end mill onto the surface (decision 0052), or, roughing, with a flat end
/// mill that leaves material on it (decision 0053).
#[allow(clippy::too_many_arguments)]
pub(super) fn surface_op(
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    library: &ToolLibrary,
    tool: Option<u32>,
    stepover: Option<f64>,
    raw_top: Option<f64>,
    rough: Option<Rough>,
    shape: Option<Shape<'_>>,
) -> Result<Operation, CamError> {
    let bad = |reason: String| CamError::Contour(reason);
    let (kind, wanted) = if rough.is_some() {
        (ToolKind::EndMill, "end mill")
    } else {
        (ToolKind::BallMill, "ball end mill")
    };
    let ball = |t: &Tool| t.kind == kind;
    let (number, cutter) = match tool {
        Some(n) => library
            .tools
            .get(&n)
            .filter(|t| ball(t))
            .map(|t| (n, t))
            .ok_or_else(|| bad(format!("tool {n} is not a {wanted}")))?,
        None => library
            .tools
            .iter()
            .filter(|(_, t)| ball(t))
            .max_by(|a, b| a.1.diameter.total_cmp(&b.1.diameter).then(b.0.cmp(a.0)))
            .map(|(n, t)| (*n, t))
            .ok_or_else(|| CamError::NoTool(format!("{wanted}: add one to the tools")))?,
    };
    let r = cutter.diameter / 2.0;
    let (usual, widest) = if rough.is_some() {
        (ROUGH_STEPOVER, ROUGH_STEPOVER_MOST)
    } else {
        (SURFACE_STEPOVER, SURFACE_STEPOVER_MOST)
    };
    let stepover = stepover.unwrap_or(cutter.diameter * usual);
    let most = cutter.diameter * widest;
    if !(stepover.is_finite() && stepover >= 0.05 && stepover <= most) {
        return Err(bad(format!(
            "the stepover must be from 0.05 to {} mm, not {stepover}",
            round3(most)
        )));
    }
    let allowance = rough
        .as_ref()
        .map_or(0.0, |x| x.allowance.unwrap_or(ROUGH_ALLOWANCE));
    if !(allowance.is_finite() && (0.0..=r).contains(&allowance)) {
        return Err(bad(format!(
            "the material left must be from 0 to {} mm, not {allowance}",
            round3(r)
        )));
    }
    let level_most = cutter.diameter
        * if rough.is_some() {
            ROUGH_DEPTH_PER_PASS
        } else {
            SURFACE_DEPTH_PER_PASS
        };
    let stepdown = rough
        .as_ref()
        .and_then(|x| x.stepdown)
        .unwrap_or(level_most);
    if !(stepdown.is_finite() && stepdown >= 0.05 && stepdown <= cutter.diameter) {
        return Err(bad(format!(
            "the depth of a level must be from 0.05 to {} mm, not {stepdown}",
            round3(cutter.diameter)
        )));
    }
    // Far enough past the part's box for the cutter to reach down its sides.
    let Sampled {
        field,
        origin: [x0, y0],
        step,
        high,
        ..
    } = sample_part(rebuilt, kernel, setup, r, allowance)?;
    let (nx, ny) = (field.nx, field.ny);
    let at_x = |i: usize| x0 + step[0] * i as f64;
    let at_y = |j: usize| y0 + step[1] * j as f64;
    if let Some(shape) = shape {
        let spacing = step[0].min(step[1]);
        let paths = match shape {
            Shape::Spiral => patterns::spiral(&field, stepover),
            Shape::Radial => patterns::radial(&field, stepover),
            Shape::Scallop => patterns::scallop(&field, stepover, r),
            Shape::Morph { sketch, document } => {
                let [a, b] = morph_curves(document, rebuilt, setup, sketch, spacing)?;
                let from_origin = |p: Vec<[f64; 2]>| {
                    p.into_iter()
                        .map(|p| [p[0] - x0, p[1] - y0])
                        .collect::<Vec<_>>()
                };
                patterns::morph(&field, &from_origin(a), &from_origin(b), stepover)
            }
        }
        .map_err(bad)?;
        let name = match shape {
            Shape::Spiral => "Spiral",
            Shape::Radial => "Radial",
            Shape::Scallop => "Scallop",
            Shape::Morph { .. } => "Morph",
        };
        return surface_paths(
            number,
            cutter,
            setup,
            &field,
            [x0, y0],
            &paths,
            raw_top.unwrap_or(0.0).max(high).max(0.0),
            stepdown,
        )
        .map(|steps| Operation {
            name: format!("{name} {} mm stepover", round3(stepover)),
            steps,
        });
    }
    // A flat end rests on whatever is highest under it; roughing keeps it
    // the allowance away, to the side and below.
    let footprint = if rough.is_some() {
        field.disc(r + allowance)
    } else {
        field.footprint(r)
    };
    let tops = field.tops(r + allowance);
    let stride = ((stepover / step[1]).floor() as usize).max(1);
    let mut rows: Vec<usize> = (0..ny).step_by(stride).collect();
    if rows.last() != Some(&(ny - 1)) {
        rows.push(ny - 1);
    }
    // Rounded up, never down into the part.
    let up = |v: f64| (v * 1000.0 - 1e-6).ceil() / 1000.0;
    let drops: Vec<Vec<f64>> = rows
        .iter()
        .map(|&j| {
            (0..nx)
                .map(|i| up(field.drop(i, j, &footprint, tops.at(i, j)) + allowance))
                .collect()
        })
        .collect();
    let lowest = drops.iter().flatten().copied().fold(f64::MAX, f64::min);
    let top = raw_top.unwrap_or(0.0).max(high).max(0.0);
    let passes = ((top - lowest) / stepdown).ceil().max(1.0) as usize;
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let ramp_feed = cutter.feed / 2.0;
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    let mut above = top;
    let mut moves = 0_usize;
    for k in 1..=passes {
        let level = top - (top - lowest) * k as f64 / passes as f64;
        for (n, (&j, drop)) in rows.iter().zip(&drops).enumerate() {
            let y = round3(at_y(j));
            // The stretches with something left after the level above.
            let mut runs: Vec<Vec<[f64; 2]>> = Vec::new();
            let mut open = false;
            for (i, &d) in drop.iter().enumerate() {
                if d < above - 1e-6 {
                    let p = [at_x(i), d.max(up(level))];
                    match runs.last_mut() {
                        Some(run) if open => run.push(p),
                        _ => runs.push(vec![p]),
                    }
                    open = true;
                } else {
                    open = false;
                }
            }
            // Back and forth.
            if n % 2 == 1 {
                runs.reverse();
                runs.iter_mut().for_each(|run| run.reverse());
            }
            for run in runs {
                if rough.is_some()
                    && run
                        .first()
                        .zip(run.last())
                        .is_none_or(|(a, b)| (b[0] - a[0]).abs() < ROUGH_SHORTEST)
                {
                    continue;
                }
                let kept = simplified(&run);
                let Some(&[x, z]) = kept.first() else {
                    continue;
                };
                let at = |x: f64, z: f64| Point3::new(round3(x), y, z);
                let cut = |x: f64, z: f64, feed: f64| {
                    Step::Move(Move::Linear {
                        to: at(x, up(z)),
                        feed,
                    })
                };
                steps.push(Step::Move(Move::Rapid { to: at(x, safe) }));
                steps.push(Step::Move(Move::Rapid {
                    to: at(x, round3(top + 0.5)),
                }));
                if rough.is_some() {
                    // A flat end mill is not plunged: it ramps in.
                    let legs = ramp_legs(&run, above);
                    let start = legs.first().and_then(|l| l.first());
                    if let Some(&[x, z]) = start {
                        steps.push(cut(x, z, ramp_feed));
                    }
                    for leg in &legs {
                        for &[x, z] in simplified(leg).iter().skip(1) {
                            steps.push(cut(x, z, ramp_feed));
                            moves += 1;
                        }
                    }
                    steps.push(cut(x, z, ramp_feed));
                } else {
                    steps.push(cut(x, z, ramp_feed));
                }
                for &[x, z] in kept.iter().skip(1) {
                    steps.push(cut(x, z, cutter.feed));
                }
                moves += kept.len();
                if let Some(&[x, _]) = kept.last() {
                    steps.push(Step::Move(Move::Rapid { to: at(x, safe) }));
                }
            }
        }
        above = level;
        if moves > 200_000 {
            return Err(bad(String::from(
                "surfacing this would take over 200000 moves: use a larger stepover or cutter",
            )));
        }
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: if rough.is_some() {
            format!(
                "Rough {} mm levels, {} mm left",
                round3(stepdown),
                round3(allowance)
            )
        } else {
            format!("Surface {} mm stepover", round3(stepover))
        },
        steps,
    })
}

/// A finishing pattern other than parallel passes.
#[derive(Clone, Copy)]
pub(super) enum Shape<'a> {
    Spiral,
    Radial,
    Scallop,
    Morph {
        sketch: Option<u32>,
        document: &'a Document,
    },
}

impl<'a> Shape<'a> {
    pub(super) fn of(
        pattern: SurfacePattern,
        curves: Option<u32>,
        document: &'a Document,
    ) -> Option<Self> {
        match pattern {
            SurfacePattern::Parallel => None,
            SurfacePattern::Spiral => Some(Self::Spiral),
            SurfacePattern::Radial => Some(Self::Radial),
            SurfacePattern::Scallop => Some(Self::Scallop),
            SurfacePattern::Morph => Some(Self::Morph {
                sketch: curves,
                document,
            }),
        }
    }
}

/// Cuts along `paths` in levels, the ball dropped onto the part at every
/// point (decision 0070). `origin` is the grid's first point.
#[allow(clippy::too_many_arguments)]
fn surface_paths(
    number: u32,
    cutter: &Tool,
    setup: &Setup,
    field: &surface::Field,
    [x0, y0]: [f64; 2],
    paths: &[patterns::Path],
    top: f64,
    stepdown: f64,
) -> Result<Vec<Step>, CamError> {
    let r = cutter.diameter / 2.0;
    let too_many = || {
        CamError::Contour(String::from(
            "surfacing this would take over 200000 moves: use a larger stepover or cutter",
        ))
    };
    if paths.iter().map(Vec::len).sum::<usize>() > 2_000_000 {
        return Err(too_many());
    }
    // Rounded up, never down into the part.
    let up = |v: f64| (v * 1000.0 - 1e-6).ceil() / 1000.0;
    let dropped: Vec<Vec<[f64; 3]>> = paths
        .iter()
        .map(|path| {
            path.iter()
                .map(|&p| [x0 + p[0], y0 + p[1], up(field.drop_at(p, r))])
                .collect()
        })
        .collect();
    let lowest = dropped
        .iter()
        .flatten()
        .map(|p| p[2])
        .fold(f64::MAX, f64::min);
    if lowest > top + 1e-6 && lowest < f64::MAX {
        return Err(CamError::Contour(String::from(
            "there is nothing under these passes to cut",
        )));
    }
    let passes = ((top - lowest) / stepdown).ceil().max(1.0) as usize;
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    let mut above = top;
    let mut moves = 0_usize;
    for k in 1..=passes {
        let level = top - (top - lowest) * k as f64 / passes as f64;
        for path in &dropped {
            // The stretches with something left after the level above.
            let mut runs: Vec<Vec<[f64; 3]>> = Vec::new();
            let mut open = false;
            for &[x, y, d] in path {
                if d < above - 1e-6 {
                    let p = [round3(x), round3(y), d.max(up(level))];
                    match runs.last_mut() {
                        Some(run) if open => run.push(p),
                        _ => runs.push(vec![p]),
                    }
                    open = true;
                } else {
                    open = false;
                }
            }
            for run in runs {
                let kept = surface::straightened(&run);
                let Some(&[x, y, z]) = kept.first() else {
                    continue;
                };
                let at = |x: f64, y: f64, z: f64| Point3::new(round3(x), round3(y), z);
                steps.push(Step::Move(Move::Rapid { to: at(x, y, safe) }));
                steps.push(Step::Move(Move::Rapid {
                    to: at(x, y, round3(top + 0.5)),
                }));
                steps.push(Step::Move(Move::Linear {
                    to: at(x, y, up(z)),
                    feed: cutter.feed / 2.0,
                }));
                for &[x, y, z] in kept.iter().skip(1) {
                    steps.push(Step::Move(Move::Linear {
                        to: at(x, y, up(z)),
                        feed: cutter.feed,
                    }));
                }
                moves += kept.len();
                if let Some(&[x, y, _]) = kept.last() {
                    steps.push(Step::Move(Move::Rapid { to: at(x, y, safe) }));
                }
            }
            if moves > 200_000 {
                return Err(too_many());
            }
        }
        above = level;
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(steps)
}

/// The two curves a morph runs between, as points in program X and Y.
fn morph_curves(
    document: &Document,
    rebuilt: &Rebuilt,
    setup: &Setup,
    sketch: Option<u32>,
    spacing: f64,
) -> Result<[Vec<[f64; 2]>; 2], CamError> {
    let bad = |reason: &str| CamError::Contour(reason.to_owned());
    let sketch = sketch.ok_or_else(|| bad("morph passes need a sketch holding two curves"))?;
    let chains = engrave::curves_in_program(document, rebuilt, setup, sketch, spacing)?;
    let [a, b] = <[_; 2]>::try_from(chains)
        .map_err(|_| bad("the morph sketch must hold exactly two curves or chains, apart"))?;
    Ok([a, b])
}
