//! Fit ten shelf and peaking bands to a graphic or response curve.

use nf_eq::{BiquadCoeffs, Channel, FilterKind, ParametricBand};
use nf_profile::{
    HeadphoneCorrection, ResponsePoint, MAX_HEADPHONE_CORRECTION_BOOST_DB,
    MIN_HEADPHONE_CORRECTION_GAIN_DB,
};
use std::cell::RefCell;

const BANDS: usize = 10;
const PARAMS: usize = BANDS * 3 + 1;
const LEVEL: usize = BANDS * 3;
const POINTS: usize = 128;
// shortcut: solved at 48 kHz, so the response can differ at other sample rates
// (about 3.6 dB at 20 kHz for 96 kHz, almost nothing below 10 kHz); solve per
// device rate if that is ever measured to matter.
const SAMPLE_RATE: f32 = 48_000.0;
const GAIN_PENALTY: f64 = 0.09;
const MIN_HZ: f64 = 20.0;
const MAX_HZ: f64 = 20_000.0;
const MIN_PEAK_Q: f64 = 0.3;
const MAX_PEAK_Q: f64 = 6.0;
const MIN_SHELF_Q: f64 = 0.4;
const MAX_SHELF_Q: f64 = 1.0;
const START_PEAK_Q: f64 = 1.4;
const START_SHELF_Q: f64 = 0.7;
const LEVEL_RANGE_DB: f64 = 40.0;
const MAX_ITERATIONS: usize = 40;
/// The first steps move only the gains and the level. A band without gain has
/// no slope in frequency or Q, so a fit that starts with all of them stalls.
const GAIN_ONLY_ITERATIONS: usize = 4;
const MAX_EVALUATIONS: usize = 60;

/// Ten fitted bands and the constant level they leave out.
#[derive(Clone)]
pub(crate) struct FittedCurve {
    pub(crate) bands: Vec<ParametricBand>,
    pub(crate) level_db: f32,
}

fn band_kind(index: usize) -> FilterKind {
    if index == 0 {
        FilterKind::LowShelf
    } else if index == BANDS - 1 {
        FilterKind::HighShelf
    } else {
        FilterKind::Peaking
    }
}

/// The curve at `hz`. Beyond either end it holds the end value, as the curve
/// export and Equalizer APO do.
fn target_db(correction: &HeadphoneCorrection, hz: f32) -> f64 {
    let [first, .., last] = correction.points.as_slice() else {
        return 0.0;
    };
    let inside = hz.clamp(first.hz, last.hz);
    f64::from(correction.point_response_db(inside).unwrap_or(0.0))
}

fn band_curve(
    kind: FilterKind,
    log_frequency: f64,
    gain_db: f64,
    log_q: f64,
    grid: &[f32; POINTS],
) -> [f64; POINTS] {
    let coeffs = BiquadCoeffs::new(
        kind,
        SAMPLE_RATE,
        2.0_f64.powf(log_frequency) as f32,
        gain_db as f32,
        2.0_f64.powf(log_q) as f32,
    );
    core::array::from_fn(|index| f64::from(coeffs.response_db(grid[index], SAMPLE_RATE)))
}

fn curves_for(x: &[f64; PARAMS], grid: &[f32; POINTS]) -> [[f64; POINTS]; BANDS] {
    core::array::from_fn(|band| {
        let base = band * 3;
        band_curve(band_kind(band), x[base], x[base + 1], x[base + 2], grid)
    })
}

fn residual_for(
    x: &[f64; PARAMS],
    curves: &[[f64; POINTS]; BANDS],
    target: &[f64; POINTS],
) -> [f64; POINTS] {
    core::array::from_fn(|index| {
        let mut model = x[LEVEL];
        for curve in curves {
            model += curve[index];
        }
        model - target[index]
    })
}

fn sum_of_squares(residual: &[f64; POINTS]) -> f64 {
    residual.iter().map(|value| value * value).sum()
}

fn gain_penalty(x: &[f64; PARAMS]) -> f64 {
    (0..BANDS)
        .map(|band| {
            let penalty = GAIN_PENALTY * x[band * 3 + 1];
            penalty * penalty
        })
        .sum()
}

fn cost_for(x: &[f64; PARAMS], curves: &[[f64; POINTS]; BANDS], target: &[f64; POINTS]) -> f64 {
    sum_of_squares(&residual_for(x, curves, target)) + gain_penalty(x)
}

fn jacobian(
    x: &[f64; PARAMS],
    curves: &[[f64; POINTS]; BANDS],
    grid: &[f32; POINTS],
    lo: &[f64; PARAMS],
    hi: &[f64; PARAMS],
) -> [[f64; PARAMS]; POINTS] {
    let mut jac = [[0.0_f64; PARAMS]; POINTS];
    for row in &mut jac {
        row[LEVEL] = 1.0;
    }
    for (band, curve) in curves.iter().enumerate() {
        let kind = band_kind(band);
        for offset in 0..3 {
            let index = band * 3 + offset;
            let base = x[index];
            let step = if base + 1e-3 <= hi[index] {
                1e-3
            } else {
                -1e-3
            };
            let mut perturbed = *x;
            perturbed[index] = (base + step).clamp(lo[index], hi[index]);
            let actual = perturbed[index] - base;
            if actual.abs() < 1e-12 {
                continue;
            }
            let perturbed_base = band * 3;
            let changed = band_curve(
                kind,
                perturbed[perturbed_base],
                perturbed[perturbed_base + 1],
                perturbed[perturbed_base + 2],
                grid,
            );
            for (row, (value, original)) in jac.iter_mut().zip(changed.iter().zip(curve.iter())) {
                row[index] = (value - original) / actual;
            }
        }
    }
    jac
}

fn solve(mut a: [[f64; PARAMS]; PARAMS], mut b: [f64; PARAMS]) -> Option<[f64; PARAMS]> {
    for column in 0..PARAMS {
        let mut pivot = column;
        for row in (column + 1)..PARAMS {
            if a[row][column].abs() > a[pivot][column].abs() {
                pivot = row;
            }
        }
        if !a[pivot][column].is_finite() || a[pivot][column].abs() < 1e-18 {
            return None;
        }
        if pivot != column {
            a.swap(column, pivot);
            b.swap(column, pivot);
        }
        let divisor = a[column][column];
        let pivot_row = a[column];
        for row in (column + 1)..PARAMS {
            let factor = a[row][column] / divisor;
            if factor == 0.0 {
                continue;
            }
            for (target, pivot) in a[row][column..].iter_mut().zip(&pivot_row[column..]) {
                *target -= factor * pivot;
            }
            b[row] -= factor * b[column];
        }
    }
    let mut x = [0.0_f64; PARAMS];
    for row in (0..PARAMS).rev() {
        let mut sum = b[row];
        for column in (row + 1)..PARAMS {
            sum -= a[row][column] * x[column];
        }
        let value = sum / a[row][row];
        if !value.is_finite() {
            return None;
        }
        x[row] = value;
    }
    Some(x)
}

thread_local! {
    /// The last fit of this thread. The plug-in reads its profile again every
    /// 300 ms, and a fit takes milliseconds.
    static LAST: RefCell<Option<(Vec<ResponsePoint>, FittedCurve)>> = const { RefCell::new(None) };
}

/// Fit ten bands to the imported curve.
pub(crate) fn fit_curve(correction: &HeadphoneCorrection) -> FittedCurve {
    LAST.with_borrow_mut(|last| match last {
        Some((points, fit)) if *points == correction.points => fit.clone(),
        _ => {
            let fit = solve_curve(correction);
            *last = Some((correction.points.clone(), fit.clone()));
            fit
        }
    })
}

/// Bounded Levenberg-Marquardt least squares, deterministic and always finite
/// for a validated correction.
fn solve_curve(correction: &HeadphoneCorrection) -> FittedCurve {
    let grid: [f32; POINTS] = core::array::from_fn(|index| {
        let t = index as f64 / (POINTS - 1) as f64;
        (MIN_HZ * (MAX_HZ / MIN_HZ).powf(t)) as f32
    });
    let target: [f64; POINTS] = core::array::from_fn(|index| target_db(correction, grid[index]));
    let mut x = [0.0_f64; PARAMS];
    let mut lo = [0.0_f64; PARAMS];
    let mut hi = [0.0_f64; PARAMS];
    for band in 0..BANDS {
        let base = band * 3;
        let centre = MIN_HZ * (MAX_HZ / MIN_HZ).powf((band as f64 + 0.5) / BANDS as f64);
        let shelf = matches!(
            band_kind(band),
            FilterKind::LowShelf | FilterKind::HighShelf
        );
        let q = if shelf { START_SHELF_Q } else { START_PEAK_Q };
        x[base] = centre.log2();
        x[base + 2] = q.log2();
        lo[base] = MIN_HZ.log2();
        hi[base] = MAX_HZ.log2();
        lo[base + 1] = f64::from(MIN_HEADPHONE_CORRECTION_GAIN_DB);
        hi[base + 1] = f64::from(MAX_HEADPHONE_CORRECTION_BOOST_DB);
        let (q_lo, q_hi) = if shelf {
            (MIN_SHELF_Q, MAX_SHELF_Q)
        } else {
            (MIN_PEAK_Q, MAX_PEAK_Q)
        };
        lo[base + 2] = q_lo.log2();
        hi[base + 2] = q_hi.log2();
    }
    lo[LEVEL] = -LEVEL_RANGE_DB;
    hi[LEVEL] = LEVEL_RANGE_DB;
    x[LEVEL] = (target.iter().sum::<f64>() / POINTS as f64).clamp(lo[LEVEL], hi[LEVEL]);

    let mut curves = curves_for(&x, &grid);
    let mut cost = cost_for(&x, &curves, &target);
    let mut lambda = 1e-2_f64;
    let mut evaluations = 0_usize;

    for iteration in 0..MAX_ITERATIONS {
        if cost < 1e-10 || evaluations >= MAX_EVALUATIONS {
            break;
        }
        let residual = residual_for(&x, &curves, &target);
        let jac = jacobian(&x, &curves, &grid, &lo, &hi);
        let mut normal = [[0.0_f64; PARAMS]; PARAMS];
        let mut gradient = [0.0_f64; PARAMS];
        for (row, &r) in jac.iter().zip(residual.iter()) {
            for (a, &ja) in row.iter().enumerate() {
                if ja == 0.0 {
                    continue;
                }
                gradient[a] += ja * r;
                for (slot, &jb) in normal[a].iter_mut().zip(row.iter()) {
                    *slot += ja * jb;
                }
            }
        }
        let penalty_weight = GAIN_PENALTY * GAIN_PENALTY;
        for band in 0..BANDS {
            let gain = band * 3 + 1;
            gradient[gain] += penalty_weight * x[gain];
            normal[gain][gain] += penalty_weight;
        }
        // A value that its limit stops would spoil the step of the others.
        let warm_up = iteration < GAIN_ONLY_ITERATIONS;
        for index in 0..PARAMS {
            let is_gain = index == LEVEL || index % 3 == 1;
            let stopped = (x[index] <= lo[index] && gradient[index] > 0.0)
                || (x[index] >= hi[index] && gradient[index] < 0.0);
            if stopped || (warm_up && !is_gain) {
                gradient[index] = 0.0;
                normal[index] = [0.0; PARAMS];
                for row in &mut normal {
                    row[index] = 0.0;
                }
                normal[index][index] = 1.0;
            }
        }
        let previous_cost = cost;
        let mut accepted = false;
        for _ in 0..6 {
            if evaluations >= MAX_EVALUATIONS {
                break;
            }
            let mut system = normal;
            for a in 0..PARAMS {
                system[a][a] = normal[a][a] * (1.0 + lambda) + 1e-12;
            }
            let Some(step) = solve(system, gradient.map(|value| -value)) else {
                lambda = (lambda * 10.0).min(1e12);
                continue;
            };
            let mut candidate = x;
            for index in 0..PARAMS {
                candidate[index] = (x[index] + step[index]).clamp(lo[index], hi[index]);
            }
            let trial_curves = curves_for(&candidate, &grid);
            let trial_cost = cost_for(&candidate, &trial_curves, &target);
            evaluations += 1;
            if trial_cost.is_finite() && trial_cost < cost {
                x = candidate;
                curves = trial_curves;
                cost = trial_cost;
                lambda = (lambda * 0.3).max(1e-9);
                accepted = true;
                break;
            }
            lambda = (lambda * 10.0).min(1e12);
        }
        let settled = !accepted || previous_cost - cost <= 1e-9 * previous_cost.max(1.0);
        if settled && !warm_up {
            break;
        }
    }

    let bands = (0..BANDS)
        .map(|band| {
            let base = band * 3;
            let kind = band_kind(band);
            let shelf = matches!(kind, FilterKind::LowShelf | FilterKind::HighShelf);
            let (q_lo, q_hi) = if shelf {
                (MIN_SHELF_Q, MAX_SHELF_Q)
            } else {
                (MIN_PEAK_Q, MAX_PEAK_Q)
            };
            ParametricBand {
                enabled: true,
                kind,
                frequency_hz: (2.0_f64.powf(x[base]) as f32).clamp(20.0, 20_000.0),
                gain_db: (x[base + 1] as f32).clamp(
                    MIN_HEADPHONE_CORRECTION_GAIN_DB,
                    MAX_HEADPHONE_CORRECTION_BOOST_DB,
                ),
                q: (2.0_f64.powf(x[base + 2]) as f32).clamp(q_lo as f32, q_hi as f32),
                channel: Channel::Both,
            }
        })
        .collect();
    FittedCurve {
        bands,
        level_db: x[LEVEL] as f32,
    }
}
