use std::cmp::Ordering;
use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::time::Instant;

use image::{DynamicImage, GenericImageView, ImageFormat, Rgba, RgbaImage};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::EditorError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BgRemoveMode {
    AutoSmart,
    DocumentSignature,
    ChromaColor,
}

impl Default for BgRemoveMode {
    fn default() -> Self {
        Self::AutoSmart
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BgBrushStroke {
    /// "keep" (restore foreground) or "erase" (force background)
    pub kind: String,
    /// Normalized radius relative to max(width, height), e.g. 0.02
    pub radius: f32,
    /// Normalized [x, y] coordinates in 0.0..=1.0
    pub points: Vec<[f32; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BgRemoveParams {
    #[serde(default)]
    pub mode: BgRemoveMode,
    /// Sensitivity from 1.0 to 100.0 (maps to CIELAB perceptual tolerance).
    #[serde(default = "default_sensitivity")]
    pub sensitivity: f32,
    /// Alpha feather / matting smoothness from 0.0 to 5.0 pixels.
    #[serde(default = "default_edge_softness")]
    pub edge_softness: f32,
    /// Only remove background regions connected to the image border.
    #[serde(default = "default_true")]
    pub connected_only: bool,
    /// Suppress background color spill and remove anti-aliased fringe halos.
    #[serde(default = "default_true")]
    pub decontaminate: bool,
    /// Sampled RGB color for ChromaColor mode.
    #[serde(default)]
    pub sample_rgb: Option<[u8; 3]>,
    /// Optional solid replacement background RGB; None outputs transparent PNG.
    #[serde(default)]
    pub output_bg_rgb: Option<[u8; 3]>,
    /// Strip EXIF/GPS/ICC metadata when saving output.
    #[serde(default = "default_true")]
    pub strip_metadata: bool,
    /// Optional max dimension for interactive preview downscaling.
    #[serde(default)]
    pub max_preview_dim: Option<u32>,
    /// Optional user brush strokes in normalized coordinates.
    #[serde(default)]
    pub strokes: Vec<BgBrushStroke>,
}

fn default_sensitivity() -> f32 {
    32.0
}
fn default_edge_softness() -> f32 {
    1.0
}
fn default_true() -> bool {
    true
}

impl Default for BgRemoveParams {
    fn default() -> Self {
        Self {
            mode: BgRemoveMode::AutoSmart,
            sensitivity: default_sensitivity(),
            edge_softness: default_edge_softness(),
            connected_only: true,
            decontaminate: true,
            sample_rgb: None,
            output_bg_rgb: None,
            strip_metadata: true,
            max_preview_dim: None,
            strokes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BgRemovePreview {
    pub png_base64: String,
    pub width: u32,
    pub height: u32,
    pub foreground_percent: f32,
    pub detected_bg_rgb: [u8; 3],
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BgRemoveSaveReport {
    pub output_path: String,
    pub width: u32,
    pub height: u32,
    pub foreground_percent: f32,
    pub detected_bg_rgb: [u8; 3],
    pub elapsed_ms: u64,
    pub metadata_stripped: bool,
}

// ============================================================================
// Stage 1: sRGB -> CIELAB (D65)
// ============================================================================

#[inline]
fn srgb_to_linear(c: u8) -> f32 {
    let v = c as f32 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn lab_f(t: f32) -> f32 {
    if t > 0.008856 {
        t.cbrt()
    } else {
        7.787 * t + 16.0 / 116.0
    }
}

#[inline]
fn rgb_to_lab(rgb: [u8; 3]) -> [f32; 3] {
    let r = srgb_to_linear(rgb[0]);
    let g = srgb_to_linear(rgb[1]);
    let b = srgb_to_linear(rgb[2]);

    let x = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047;
    let y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
    let z = (0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883;

    let fx = lab_f(x);
    let fy = lab_f(y);
    let fz = lab_f(z);

    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

#[inline]
fn delta_e_sq(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dl = a[0] - b[0];
    let da = a[1] - b[1];
    let db = a[2] - b[2];
    dl * dl + da * da + db * db
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if edge1 <= edge0 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ============================================================================
// Stage 2: Fast Parallel Border Clustering, Sobel Edge Map, O(N) Geodesic Sweep
// ============================================================================

fn sample_border_pixels(rgba: &RgbaImage) -> Vec<[u8; 3]> {
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return vec![[255, 255, 255]];
    }
    let step_x = (w / 48).max(1);
    let step_y = (h / 48).max(1);
    let mut samples = Vec::with_capacity(256);

    for x in (0..w).step_by(step_x as usize) {
        let p = rgba.get_pixel(x, 0);
        samples.push([p[0], p[1], p[2]]);
    }
    for y in (0..h).step_by(step_y as usize) {
        let pl = rgba.get_pixel(0, y);
        let pr = rgba.get_pixel(w - 1, y);
        samples.push([pl[0], pl[1], pl[2]]);
        samples.push([pr[0], pr[1], pr[2]]);
    }
    let corner_w = (w / 5).max(1);
    for x in (0..corner_w).step_by(step_x as usize) {
        let p = rgba.get_pixel(x, h - 1);
        samples.push([p[0], p[1], p[2]]);
    }
    for x in ((w - corner_w)..w).step_by(step_x as usize) {
        let p = rgba.get_pixel(x, h - 1);
        samples.push([p[0], p[1], p[2]]);
    }
    if samples.is_empty() {
        samples.push([255, 255, 255]);
    }
    samples
}

fn kmeans_clusters(samples: &[[u8; 3]], k_max: usize) -> (Vec<[f32; 3]>, [u8; 3]) {
    let labs: Vec<[f32; 3]> = samples.iter().copied().map(rgb_to_lab).collect();
    let n = labs.len();
    if n == 0 {
        return (vec![[100.0, 0.0, 0.0]], [255, 255, 255]);
    }
    let k = k_max.min(n).max(1);
    let mut centers = Vec::with_capacity(k);
    for i in 0..k {
        centers.push(labs[(i * n) / k]);
    }

    let mut counts = vec![0usize; k];
    for _ in 0..6 {
        let mut sums = vec![[0.0f32; 3]; k];
        counts.fill(0);
        for &lab in &labs {
            let mut best_c = 0;
            let mut best_d = f32::MAX;
            for (ci, &c) in centers.iter().enumerate() {
                let d = delta_e_sq(lab, c);
                if d < best_d {
                    best_d = d;
                    best_c = ci;
                }
            }
            sums[best_c][0] += lab[0];
            sums[best_c][1] += lab[1];
            sums[best_c][2] += lab[2];
            counts[best_c] += 1;
        }
        for ci in 0..k {
            if counts[ci] > 0 {
                let cnt = counts[ci] as f32;
                centers[ci] = [sums[ci][0] / cnt, sums[ci][1] / cnt, sums[ci][2] / cnt];
            }
        }
    }

    let dominant_ci = counts
        .iter()
        .enumerate()
        .max_by_key(|(_, &c)| c)
        .map(|(i, _)| i)
        .unwrap_or(0);
    let dominant_center = centers[dominant_ci];
    let mut best_rgb = samples[0];
    let mut best_dist = f32::MAX;
    for (i, &lab) in labs.iter().enumerate() {
        let d = delta_e_sq(lab, dominant_center);
        if d < best_dist {
            best_dist = d;
            best_rgb = samples[i];
        }
    }

    // Filter out minor border clusters caused by foreground subjects touching the image edge
    // (e.g., boots, coat, or hair at the bottom/top edge) so they never pollute background detection.
    let dom_count = counts[dominant_ci];
    let dom_neutral = dominant_center[1] * dominant_center[1] + dominant_center[2] * dominant_center[2] < 100.0;
    let mut filtered_centers = Vec::with_capacity(k);
    for (ci, &c) in centers.iter().enumerate() {
        if ci == dominant_ci {
            filtered_centers.push(c);
            continue;
        }
        let cnt = counts[ci];
        if cnt * 100 < n * 12 {
            continue;
        }
        let dist_to_dom = delta_e_sq(c, dominant_center).sqrt();
        let c_chroma_sq = c[1] * c[1] + c[2] * c[2];
        if dom_count * 100 >= n * 50 && dom_neutral && dist_to_dom > 32.0 && c_chroma_sq > 324.0 && cnt * 100 < n * 30 {
            continue;
        }
        filtered_centers.push(c);
    }
    if filtered_centers.is_empty() {
        filtered_centers.push(dominant_center);
    }

    (filtered_centers, best_rgb)
}

#[inline]
fn is_warm_skin_lab(lab: [f32; 3]) -> bool {
    // Warm peach/tan/olive skin: positive a* (redness), stronger positive b* (yellowness),
    // moderate-to-high lightness. Distinguishes skin from neutral white/grey or pinkish hair bleed.
    lab[0] > 42.0 && lab[1] > 2.0 && lab[2] > 4.5 && (lab[1] * lab[1] + lab[2] * lab[2]) > 56.0
}

#[inline]
fn chroma_weight_for_lab(lab: [f32; 3], neutral_bg: bool) -> f32 {
    if !neutral_bg {
        1.0
    } else if is_warm_skin_lab(lab) {
        2.25
    } else {
        1.2
    }
}

#[inline]
fn weighted_lab_dist(a: [f32; 3], b: [f32; 3], neutral_bg: bool) -> f32 {
    let cw = chroma_weight_for_lab(a, neutral_bg).max(chroma_weight_for_lab(b, neutral_bg));
    let dl = a[0] - b[0];
    let da = (a[1] - b[1]) * cw;
    let db = (a[2] - b[2]) * cw;
    (dl * dl + da * da + db * db).sqrt()
}

#[inline]
fn nearest_cluster_dist(lab: [f32; 3], clusters: &[[f32; 3]], neutral_bg: bool) -> f32 {
    let mut best = f32::MAX;
    let cw = chroma_weight_for_lab(lab, neutral_bg);
    for &c in clusters {
        let dl = lab[0] - c[0];
        let da = (lab[1] - c[1]) * cw;
        let db = (lab[2] - c[2]) * cw;
        let d = dl * dl + da * da + db * db;
        if d < best {
            best = d;
        }
    }
    best.sqrt()
}

/// Fast O(N) 8-connected Diagonal-Gated Accumulated-Barrier Geodesic Sweep from image borders.
/// Enters narrow diagonal hair-strand gaps while blocking diagonal leaks across thin skin/outline walls.
fn compute_auto_or_chroma_alpha(
    rgba: &RgbaImage,
    labs: &[[f32; 3]],
    clusters: &[[f32; 3]],
    params: &BgRemoveParams,
) -> Vec<u8> {
    let (w_u32, h_u32) = rgba.dimensions();
    let w = w_u32 as usize;
    let h = h_u32 as usize;
    let total = w * h;
    let s = params.sensitivity.clamp(1.0, 100.0);
    let tol = if s <= 50.0 {
        4.0 + (s - 1.0) * (16.0 / 49.0)
    } else {
        20.0 + (s - 50.0) * 0.24
    };
    let neutral_bg = params.mode == BgRemoveMode::AutoSmart
        && clusters
            .iter()
            .all(|c| c[1] * c[1] + c[2] * c[2] < 81.0);

    let color_dists: Vec<f32> = labs
        .par_iter()
        .map(|&lab| nearest_cluster_dist(lab, clusters, neutral_bg))
        .collect();

    if !params.connected_only {
        return color_dists
            .par_iter()
            .map(|&d| {
                let a = smoothstep(tol * 0.72, tol * 1.18, d);
                (a * 255.0).round() as u8
            })
            .collect();
    }

    let mut barrier = vec![f32::MAX; total];
    let seed_thresh = tol * 0.5;

    for x in 0..w {
        barrier[x] = (color_dists[x] - seed_thresh).max(0.0);
        if h > 1 {
            let b = (h - 1) * w + x;
            barrier[b] = (color_dists[b] - seed_thresh).max(0.0);
        }
    }
    for y in 1..h.saturating_sub(1) {
        let l = y * w;
        let r = y * w + (w - 1);
        barrier[l] = (color_dists[l] - seed_thresh).max(0.0);
        barrier[r] = (color_dists[r] - seed_thresh).max(0.0);
    }

    const NOISE_FLOOR: f32 = 8.5;
    const BARRIER_GAIN: f32 = 1.20;
    let diag_wall_gate = (tol * 1.65).min(26.0);

    #[inline(always)]
    fn relax(
        idx: usize,
        nidx: usize,
        labs: &[[f32; 3]],
        barrier: &mut [f32],
        neutral_bg: bool,
    ) {
        let nb = barrier[nidx];
        if nb >= barrier[idx] {
            return;
        }
        let jump = weighted_lab_dist(labs[idx], labs[nidx], neutral_bg);
        let step = (jump - NOISE_FLOOR).max(0.0) * BARRIER_GAIN;
        let cand = nb + step;
        if cand < barrier[idx] {
            barrier[idx] = cand;
        }
    }

    #[inline(always)]
    fn relax_diag(
        idx: usize,
        nidx: usize,
        side1: usize,
        side2: usize,
        gate: f32,
        color_dists: &[f32],
        labs: &[[f32; 3]],
        barrier: &mut [f32],
        neutral_bg: bool,
    ) {
        if color_dists[side1].min(color_dists[side2]) >= gate {
            return;
        }
        relax(idx, nidx, labs, barrier, neutral_bg);
    }

    if w >= 3 && h >= 3 {
        for _ in 0..2 {
            // Top-left to bottom-right
            for y in 1..(h - 1) {
                let row = y * w;
                for x in 1..(w - 1) {
                    let idx = row + x;
                    relax(idx, idx - 1, labs, &mut barrier, neutral_bg);
                    relax(idx, idx - w, labs, &mut barrier, neutral_bg);
                    relax_diag(idx, idx - w - 1, idx - 1, idx - w, diag_wall_gate, &color_dists, labs, &mut barrier, neutral_bg);
                    relax_diag(idx, idx - w + 1, idx + 1, idx - w, diag_wall_gate, &color_dists, labs, &mut barrier, neutral_bg);
                }
            }
            // Bottom-right to top-left
            for y in (1..(h - 1)).rev() {
                let row = y * w;
                for x in (1..(w - 1)).rev() {
                    let idx = row + x;
                    relax(idx, idx + 1, labs, &mut barrier, neutral_bg);
                    relax(idx, idx + w, labs, &mut barrier, neutral_bg);
                    relax_diag(idx, idx + w + 1, idx + 1, idx + w, diag_wall_gate, &color_dists, labs, &mut barrier, neutral_bg);
                    relax_diag(idx, idx + w - 1, idx - 1, idx + w, diag_wall_gate, &color_dists, labs, &mut barrier, neutral_bg);
                }
            }
            // Top-right to bottom-left
            for y in 1..(h - 1) {
                let row = y * w;
                for x in (1..(w - 1)).rev() {
                    let idx = row + x;
                    relax(idx, idx + 1, labs, &mut barrier, neutral_bg);
                    relax(idx, idx - w, labs, &mut barrier, neutral_bg);
                    relax_diag(idx, idx - w + 1, idx + 1, idx - w, diag_wall_gate, &color_dists, labs, &mut barrier, neutral_bg);
                    relax_diag(idx, idx - w - 1, idx - 1, idx - w, diag_wall_gate, &color_dists, labs, &mut barrier, neutral_bg);
                }
            }
            // Bottom-left to top-right
            for y in (1..(h - 1)).rev() {
                let row = y * w;
                for x in 1..(w - 1) {
                    let idx = row + x;
                    relax(idx, idx - 1, labs, &mut barrier, neutral_bg);
                    relax(idx, idx + w, labs, &mut barrier, neutral_bg);
                    relax_diag(idx, idx + w - 1, idx - 1, idx + w, diag_wall_gate, &color_dists, labs, &mut barrier, neutral_bg);
                    relax_diag(idx, idx + w + 1, idx + 1, idx + w, diag_wall_gate, &color_dists, labs, &mut barrier, neutral_bg);
                }
            }
        }
    }

    (0..total)
        .into_par_iter()
        .map(|i| {
            let cost = color_dists[i] + barrier[i];
            let a = smoothstep(tol * 0.72, tol * 1.18, cost);
            (a * 255.0).round() as u8
        })
        .collect()
}

fn compute_document_signature_alpha(
    rgba: &RgbaImage,
    labs: &[[f32; 3]],
    params: &BgRemoveParams,
) -> (Vec<u8>, [u8; 3]) {
    let (w_u32, h_u32) = rgba.dimensions();
    let w = w_u32 as usize;
    let h = h_u32 as usize;
    let total = w * h;

    let mut global_sample: Vec<[f32; 3]> =
        labs.iter().step_by((total / 1024).max(1)).copied().collect();
    global_sample.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(Ordering::Equal));
    let global_paper = global_sample
        .get((global_sample.len() * 90 / 100).min(global_sample.len().saturating_sub(1)))
        .copied()
        .unwrap_or([92.0, 0.0, 0.0]);

    let gx = (w / 32).clamp(1, 16);
    let gy = (h / 32).clamp(1, 16);
    let mut tile_paper = vec![global_paper; gx * gy];

    for ty in 0..gy {
        let y0 = (ty * h) / gy;
        let y1 = (((ty + 1) * h) / gy).max(y0 + 1).min(h);
        for tx in 0..gx {
            let x0 = (tx * w) / gx;
            let x1 = (((tx + 1) * w) / gx).max(x0 + 1).min(w);
            let mut tile_labs = Vec::with_capacity(((x1 - x0) * (y1 - y0)) / 4 + 4);
            let step = ((x1 - x0).min(y1 - y0) / 8).max(1);
            for y in (y0..y1).step_by(step) {
                for x in (x0..x1).step_by(step) {
                    tile_labs.push(labs[y * w + x]);
                }
            }
            if !tile_labs.is_empty() {
                tile_labs.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(Ordering::Equal));
                let p85 = tile_labs[(tile_labs.len() * 85 / 100).min(tile_labs.len() - 1)];
                if p85[0] >= global_paper[0] * 0.65 {
                    tile_paper[ty * gx + tx] = p85;
                }
            }
        }
    }

    let mut avg_paper_rgb = [255u8, 255, 255];
    if let Some(p) = rgba
        .pixels()
        .max_by_key(|p| p[0] as u16 + p[1] as u16 + p[2] as u16)
    {
        avg_paper_rgb = [p[0], p[1], p[2]];
    }

    let tol = 7.0 + params.sensitivity.clamp(1.0, 100.0) * 0.45;
    let mut alpha = vec![255u8; total];
    alpha.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let fy = (y as f32 + 0.5) * gy as f32 / h.max(1) as f32 - 0.5;
        let ty0 = (fy.floor() as isize).clamp(0, gy as isize - 1) as usize;
        let ty1 = (ty0 + 1).min(gy - 1);
        let wy = (fy - ty0 as f32).clamp(0.0, 1.0);

        for x in 0..w {
            let fx = (x as f32 + 0.5) * gx as f32 / w.max(1) as f32 - 0.5;
            let tx0 = (fx.floor() as isize).clamp(0, gx as isize - 1) as usize;
            let tx1 = (tx0 + 1).min(gx - 1);
            let wx = (fx - tx0 as f32).clamp(0.0, 1.0);

            let c00 = tile_paper[ty0 * gx + tx0];
            let c10 = tile_paper[ty0 * gx + tx1];
            let c01 = tile_paper[ty1 * gx + tx0];
            let c11 = tile_paper[ty1 * gx + tx1];

            let mut paper_lab = [0.0f32; 3];
            for k in 0..3 {
                let top = c00[k] * (1.0 - wx) + c10[k] * wx;
                let bot = c01[k] * (1.0 - wx) + c11[k] * wx;
                paper_lab[k] = top * (1.0 - wy) + bot * wy;
            }

            let px = labs[y * w + x];
            let dark_diff = (paper_lab[0] - px[0]).max(0.0);
            let chroma_diff =
                ((px[1] - paper_lab[1]).powi(2) + (px[2] - paper_lab[2]).powi(2)).sqrt();
            let ink_strength = dark_diff.max(chroma_diff * 1.25);

            let a = smoothstep(tol * 0.55, tol * 1.1, ink_strength);
            row[x] = (a * 255.0).round() as u8;
        }
    });

    (alpha, avg_paper_rgb)
}

// ============================================================================
// Stage 3: Brush Strokes, Guided Filter Matting, Color-Line Defringe
// ============================================================================

#[inline]
fn dist_sq_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let abx = bx - ax;
    let aby = by - ay;
    let len_sq = abx * abx + aby * aby;
    if len_sq <= 1e-6 {
        let dx = px - ax;
        let dy = py - ay;
        return dx * dx + dy * dy;
    }
    let t = (((px - ax) * abx + (py - ay) * aby) / len_sq).clamp(0.0, 1.0);
    let cx = ax + t * abx;
    let cy = ay + t * aby;
    let dx = px - cx;
    let dy = py - cy;
    dx * dx + dy * dy
}

fn apply_brush_strokes(
    alpha: &mut [u8],
    protected_keep: &mut [bool],
    w: usize,
    h: usize,
    strokes: &[BgBrushStroke],
) {
    if strokes.is_empty() || w == 0 || h == 0 {
        return;
    }
    let max_dim = w.max(h) as f32;
    let wf = w as f32;
    let hf = h as f32;

    for stroke in strokes {
        if stroke.points.is_empty() {
            continue;
        }
        let is_keep = stroke.kind == "keep";
        let r = (stroke.radius * max_dim).clamp(1.5, 250.0);
        let r_outer = r + 1.5;
        let r_inner = (r - 1.5).max(0.0);
        let r_outer_sq = r_outer * r_outer;

        let mut min_x = wf;
        let mut max_x = 0.0f32;
        let mut min_y = hf;
        let mut max_y = 0.0f32;
        for pt in &stroke.points {
            let x = pt[0].clamp(0.0, 1.0) * wf;
            let y = pt[1].clamp(0.0, 1.0) * hf;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        let x0 = (min_x - r_outer - 1.0).floor().max(0.0) as usize;
        let x1 = (max_x + r_outer + 1.0).ceil().min(wf) as usize;
        let y0 = (min_y - r_outer - 1.0).floor().max(0.0) as usize;
        let y1 = (max_y + r_outer + 1.0).ceil().min(hf) as usize;

        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let mut best_sq = f32::MAX;
                if stroke.points.len() == 1 {
                    let ax = stroke.points[0][0] * wf;
                    let ay = stroke.points[0][1] * hf;
                    best_sq = (px - ax) * (px - ax) + (py - ay) * (py - ay);
                } else {
                    for seg in stroke.points.windows(2) {
                        let d2 = dist_sq_to_segment(
                            px,
                            py,
                            seg[0][0] * wf,
                            seg[0][1] * hf,
                            seg[1][0] * wf,
                            seg[1][1] * hf,
                        );
                        if d2 < best_sq {
                            best_sq = d2;
                        }
                    }
                }
                if best_sq <= r_outer_sq {
                    let d = best_sq.sqrt();
                    let w_brush = if d <= r_inner {
                        1.0
                    } else {
                        1.0 - smoothstep(r_inner, r_outer, d)
                    };
                    let idx = y * w + x;
                    if is_keep {
                        alpha[idx] = (alpha[idx] as f32 + (255.0 - alpha[idx] as f32) * w_brush)
                            .round()
                            .clamp(0.0, 255.0) as u8;
                        if w_brush > 0.4 {
                            protected_keep[idx] = true;
                        }
                    } else {
                        alpha[idx] = (alpha[idx] as f32 * (1.0 - w_brush))
                            .round()
                            .clamp(0.0, 255.0) as u8;
                        if w_brush > 0.4 {
                            protected_keep[idx] = false;
                        }
                    }
                }
            }
        }
    }
}

fn despeckle_alpha(alpha: &mut [u8], protected_keep: &[bool], w: usize, h: usize) {
    if w < 3 || h < 3 {
        return;
    }
    let src = alpha.to_vec();
    alpha.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        if y == 0 || y == h - 1 {
            return;
        }
        for x in 1..(w - 1) {
            let idx = y * w + x;
            if protected_keep[idx] {
                continue;
            }
            let c = src[idx];
            let mut fg_neighbors = 0u8;
            for dy in [-1isize, 0, 1] {
                for dx in [-1isize, 0, 1] {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let n = src[((y as isize + dy) as usize) * w + ((x as isize + dx) as usize)];
                    if n >= 128 {
                        fg_neighbors += 1;
                    }
                }
            }
            if c >= 200 && fg_neighbors <= 1 {
                row[x] = 0;
            } else if c <= 40 && fg_neighbors >= 7 {
                row[x] = 255;
            }
        }
    });
}

/// Parallel Closed-form 2-Ring Color-Line Defringe + Spill Un-mixing.
/// Samples true solid interior foreground (>= 3px from background) so 2px JPEG halos
/// around hair/coats are cleanly removed & unmixed instead of referencing outer halo pixels.
fn refine_defringe_and_unmix(
    rgba: &mut RgbaImage,
    alpha: &mut [u8],
    pre_feather_alpha: &[u8],
    protected_keep: &[bool],
    bg_rgb: [u8; 3],
    decontaminate: bool,
) {
    let (w_u32, h_u32) = rgba.dimensions();
    let w = w_u32 as usize;
    let h = h_u32 as usize;
    if w < 3 || h < 3 {
        return;
    }

    let bg_r = bg_rgb[0] as f32;
    let bg_g = bg_rgb[1] as f32;
    let bg_b = bg_rgb[2] as f32;
    let src_alpha = alpha.to_vec();
    let src_raw = rgba.as_raw().to_vec();

    // Ring 1: pixels touching background (alpha <= 32) or partial alpha
    let mut ring1 = vec![false; w * h];
    ring1.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let y0 = y.saturating_sub(1);
        let y1 = (y + 1).min(h - 1);
        for x in 0..w {
            let idx = y * w + x;
            if protected_keep[idx] || src_alpha[idx] == 0 {
                continue;
            }
            let x0 = x.saturating_sub(1);
            let x1 = (x + 1).min(w - 1);
            let mut touches_bg = pre_feather_alpha[idx] < 250 || src_alpha[idx] < 250;
            if !touches_bg {
                'search: for ny in y0..=y1 {
                    for nx in x0..=x1 {
                        if src_alpha[ny * w + nx] <= 32 {
                            touches_bg = true;
                            break 'search;
                        }
                    }
                }
            }
            row[x] = touches_bg;
        }
    });

    // Ring 2 (2-pixel unknown trimap band): catches 2px JPEG compression halos around hair/garments
    let mut is_boundary = vec![false; w * h];
    is_boundary
        .par_chunks_mut(w)
        .enumerate()
        .for_each(|(y, row)| {
            let y0 = y.saturating_sub(1);
            let y1 = (y + 1).min(h - 1);
            for x in 0..w {
                let idx = y * w + x;
                if protected_keep[idx] || src_alpha[idx] == 0 {
                    continue;
                }
                if ring1[idx] {
                    row[x] = true;
                    continue;
                }
                let x0 = x.saturating_sub(1);
                let x1 = (x + 1).min(w - 1);
                let mut near_ring1 = false;
                'r2: for ny in y0..=y1 {
                    for nx in x0..=x1 {
                        if ring1[ny * w + nx] {
                            near_ring1 = true;
                            break 'r2;
                        }
                    }
                }
                row[x] = near_ring1;
            }
        });

    let results: Vec<(u8, [u8; 3])> = (0..(w * h))
        .into_par_iter()
        .map(|idx| {
            let p_off = idx * 4;
            let orig_rgb = [src_raw[p_off], src_raw[p_off + 1], src_raw[p_off + 2]];
            if !is_boundary[idx] {
                return (src_alpha[idx], orig_rgb);
            }

            let x = idx % w;
            let y = idx / w;
            let obs_r = orig_rgb[0] as f32;
            let obs_g = orig_rgb[1] as f32;
            let obs_b = orig_rgb[2] as f32;

            let y0 = y.saturating_sub(5);
            let y1 = (y + 5).min(h - 1);
            let x0 = x.saturating_sub(5);
            let x1 = (x + 5).min(w - 1);

            struct FgMatch {
                rgb: [f32; 3],
                proj: f32,
                perp_dist: f32,
            }
            let mut best_solid: Option<FgMatch> = None;
            let mut best_solid_score = f32::MAX;
            let mut fallback_fg: Option<FgMatch> = None;
            let mut fallback_score = f32::MAX;

            for ny in y0..=y1 {
                for nx in x0..=x1 {
                    let nidx = ny * w + nx;
                    if pre_feather_alpha[nidx] < 250 || src_alpha[nidx] < 250 {
                        continue;
                    }
                    let noff = nidx * 4;
                    let fg_r = src_raw[noff] as f32;
                    let fg_g = src_raw[noff + 1] as f32;
                    let fg_b = src_raw[noff + 2] as f32;
                    let vr = fg_r - bg_r;
                    let vg = fg_g - bg_g;
                    let vb = fg_b - bg_b;
                    let v_len_sq = vr * vr + vg * vg + vb * vb;
                    if v_len_sq <= 140.0 {
                        continue;
                    }
                    let proj = ((obs_r - bg_r) * vr
                        + (obs_g - bg_g) * vg
                        + (obs_b - bg_b) * vb)
                        / v_len_sq;
                    let proj_c = proj.clamp(0.0, 1.0);
                    let pr = bg_r + proj_c * vr;
                    let pg = bg_g + proj_c * vg;
                    let pb = bg_b + proj_c * vb;
                    let perp_sq =
                        (obs_r - pr).powi(2) + (obs_g - pg).powi(2) + (obs_b - pb).powi(2);
                    let d2 = ((nx as isize - x as isize).pow(2)
                        + (ny as isize - y as isize).pow(2)) as f32;
                    let out_range_pen = if proj < -0.05 || proj > 1.15 {
                        900.0
                    } else {
                        0.0
                    };

                    if !is_boundary[nidx] {
                        let score = perp_sq + d2 * 16.0 + out_range_pen;
                        if score < best_solid_score {
                            best_solid_score = score;
                            best_solid = Some(FgMatch {
                                rgb: [fg_r, fg_g, fg_b],
                                proj: proj_c,
                                perp_dist: perp_sq.sqrt(),
                            });
                        }
                    } else if !ring1[nidx] {
                        // Fallback for very thin 2-3px strands with no >=3px core
                        let score = perp_sq + d2 * 16.0 + out_range_pen - v_len_sq * 0.02;
                        if score < fallback_score {
                            fallback_score = score;
                            fallback_fg = Some(FgMatch {
                                rgb: [fg_r, fg_g, fg_b],
                                proj: proj_c,
                                perp_dist: perp_sq.sqrt(),
                            });
                        }
                    }
                }
            }

            let best_match = best_solid.or(fallback_fg);
            let mut a_f = src_alpha[idx] as f32 / 255.0;
            let mut out_a = src_alpha[idx];
            let was_solid = pre_feather_alpha[idx] >= 248;
            let mut matched_mixed_edge = false;

            let obs_is_skin = is_warm_skin_lab(rgb_to_lab(orig_rgb));

            if let Some(ref m) = best_match {
                let fg_u8 = [
                    m.rgb[0].round().clamp(0.0, 255.0) as u8,
                    m.rgb[1].round().clamp(0.0, 255.0) as u8,
                    m.rgb[2].round().clamp(0.0, 255.0) as u8,
                ];
                let fg_is_skin = is_warm_skin_lab(rgb_to_lab(fg_u8));
                let skin_mismatch = obs_is_skin && !fg_is_skin;

                if !skin_mismatch {
                    let is_mixed_line = if was_solid {
                        m.perp_dist < 24.0 && m.proj < 0.72
                    } else {
                        m.perp_dist < 26.0
                    };
                    if is_mixed_line {
                        if m.proj < 0.16 {
                            return (0, orig_rgb);
                        }
                        a_f = a_f.min(m.proj);
                        out_a = (a_f * 255.0).round() as u8;
                        matched_mixed_edge = m.proj < 0.85;
                    }
                }
            }

            if decontaminate && a_f > 0.05 && a_f < 0.96 && (!was_solid || matched_mixed_edge) {
                if let Some(m) = best_match {
                    if m.perp_dist < 32.0 {
                        let [fg_r, fg_g, fg_b] = m.rgb;
                        let denom = a_f.max(0.55);
                        let ur = ((obs_r - (1.0 - a_f) * bg_r) / denom).clamp(0.0, 255.0);
                        let ug = ((obs_g - (1.0 - a_f) * bg_g) / denom).clamp(0.0, 255.0);
                        let ub = ((obs_b - (1.0 - a_f) * bg_b) / denom).clamp(0.0, 255.0);
                        let t_fg = ((0.88 - a_f) / 0.55).clamp(0.0, 0.88);
                        let mr = ur * (1.0 - t_fg) + fg_r * t_fg;
                        let mg = ug * (1.0 - t_fg) + fg_g * t_fg;
                        let mb = ub * (1.0 - t_fg) + fg_b * t_fg;

                        let orig_lum = 0.299 * obs_r + 0.587 * obs_g + 0.114 * obs_b;
                        let fg_lum = 0.299 * fg_r + 0.587 * fg_g + 0.114 * fg_b;
                        let new_lum = 0.299 * mr + 0.587 * mg + 0.114 * mb;
                        if new_lum >= orig_lum.min(fg_lum) * 0.85 {
                            return (
                                out_a,
                                [
                                    mr.round().clamp(0.0, 255.0) as u8,
                                    mg.round().clamp(0.0, 255.0) as u8,
                                    mb.round().clamp(0.0, 255.0) as u8,
                                ],
                            );
                        }
                        return (
                            out_a,
                            [
                                fg_r.round().clamp(0.0, 255.0) as u8,
                                fg_g.round().clamp(0.0, 255.0) as u8,
                                fg_b.round().clamp(0.0, 255.0) as u8,
                            ],
                        );
                    }
                } else {
                    let denom = a_f.max(0.65);
                    let ur = ((obs_r - (1.0 - a_f) * bg_r) / denom).clamp(0.0, 255.0);
                    let ug = ((obs_g - (1.0 - a_f) * bg_g) / denom).clamp(0.0, 255.0);
                    let ub = ((obs_b - (1.0 - a_f) * bg_b) / denom).clamp(0.0, 255.0);
                    let orig_lum = 0.299 * obs_r + 0.587 * obs_g + 0.114 * obs_b;
                    let new_lum = 0.299 * ur + 0.587 * ug + 0.114 * ub;
                    if new_lum >= orig_lum * 0.72 {
                        return (out_a, [ur.round() as u8, ug.round() as u8, ub.round() as u8]);
                    }
                }
            }

            (out_a, orig_rgb)
        })
        .collect();

    let raw_mut = rgba.as_flat_samples_mut().samples;
    for (i, (a, rgb)) in results.into_iter().enumerate() {
        alpha[i] = a;
        let off = i * 4;
        raw_mut[off] = rgb[0];
        raw_mut[off + 1] = rgb[1];
        raw_mut[off + 2] = rgb[2];
    }
}

/// Remove tiny disconnected floating halo/JPEG smudges outside the main subject.
fn remove_tiny_islands(alpha: &mut [u8], protected_keep: &[bool], w: usize, h: usize) {
    let total = w * h;
    if total < 10_000 || w < 4 || h < 4 {
        return;
    }
    let min_island_px = (total / 8000).clamp(16, 36);
    let mut visited = vec![false; total];
    let mut queue = Vec::with_capacity(64);

    for start in 0..total {
        if visited[start] || alpha[start] < 48 {
            continue;
        }
        visited[start] = true;
        queue.clear();
        queue.push(start);
        let mut head = 0usize;
        let mut has_keep = protected_keep[start];

        while head < queue.len() {
            let cur = queue[head];
            head += 1;
            let cx = cur % w;
            let cy = cur / w;
            let y0 = cy.saturating_sub(1);
            let y1 = (cy + 1).min(h - 1);
            let x0 = cx.saturating_sub(1);
            let x1 = (cx + 1).min(w - 1);
            for ny in y0..=y1 {
                for nx in x0..=x1 {
                    let nidx = ny * w + nx;
                    if !visited[nidx] && alpha[nidx] >= 48 {
                        visited[nidx] = true;
                        if protected_keep[nidx] {
                            has_keep = true;
                        }
                        queue.push(nidx);
                    }
                }
            }
        }

        if !has_keep && queue.len() < min_island_px {
            for &idx in &queue {
                alpha[idx] = 0;
            }
        }
    }
}

/// Inward-biased edge feathering: smoothly anti-aliases boundary edges without eroding narrow limbs.
fn feather_alpha_inward(alpha: &mut [u8], protected_keep: &[bool], w: usize, h: usize, radius: f32) {
    if radius <= 0.1 || w < 3 || h < 3 {
        return;
    }
    let r = (radius * 0.4).clamp(0.5, 2.0).ceil() as isize;
    let sigma = (radius * 0.25).max(0.35);
    let mut kernel = Vec::with_capacity((2 * r + 1) as usize);
    let mut ksum = 0.0f32;
    for i in -r..=r {
        let v = (-(i * i) as f32 / (2.0 * sigma * sigma)).exp();
        kernel.push(v);
        ksum += v;
    }
    for v in &mut kernel {
        *v /= ksum;
    }

    let src = alpha.to_vec();
    let mut horiz = vec![0.0f32; w * h];
    horiz.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let mut acc = 0.0f32;
            for (ki, dx) in (-r..=r).enumerate() {
                let xx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                acc += src[y * w + xx] as f32 * kernel[ki];
            }
            row[x] = acc;
        }
    });

    alpha.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        if y == 0 || y == h - 1 {
            return;
        }
        for x in 1..(w - 1) {
            let idx = y * w + x;
            if protected_keep[idx] || src[idx] == 0 {
                continue;
            }
            let mut acc = 0.0f32;
            for (ki, dy) in (-r..=r).enumerate() {
                let yy = (y as isize + dy).clamp(0, h as isize - 1) as usize;
                acc += horiz[yy * w + x] * kernel[ki];
            }
            if acc < src[idx] as f32 - 0.5 {
                row[x] = acc.min(src[idx] as f32).round().clamp(0.0, 255.0) as u8;
            }
        }
    });
}

// ============================================================================
// Core Pipeline & Public API
// ============================================================================

fn run_bg_remove_pipeline(img: DynamicImage, params: &BgRemoveParams) -> (RgbaImage, [u8; 3], f32) {
    let mut rgba = img.to_rgba8();
    let (w_u32, h_u32) = rgba.dimensions();
    let w = w_u32 as usize;
    let h = h_u32 as usize;
    let total = (w * h).max(1);

    let labs: Vec<[f32; 3]> = rgba
        .as_raw()
        .par_chunks_exact(4)
        .map(|px| rgb_to_lab([px[0], px[1], px[2]]))
        .collect();

    let (mut alpha, detected_bg_rgb) = match params.mode {
        BgRemoveMode::AutoSmart => {
            let samples = sample_border_pixels(&rgba);
            let (clusters, bg_rgb) = kmeans_clusters(&samples, 3);
            let a = compute_auto_or_chroma_alpha(&rgba, &labs, &clusters, params);
            (a, bg_rgb)
        }
        BgRemoveMode::ChromaColor => {
            let target = params.sample_rgb.unwrap_or_else(|| {
                let p = rgba.get_pixel(0, 0);
                [p[0], p[1], p[2]]
            });
            let clusters = vec![rgb_to_lab(target)];
            let a = compute_auto_or_chroma_alpha(&rgba, &labs, &clusters, params);
            (a, target)
        }
        BgRemoveMode::DocumentSignature => compute_document_signature_alpha(&rgba, &labs, params),
    };

    let mut protected_keep = vec![false; total];
    apply_brush_strokes(&mut alpha, &mut protected_keep, w, h, &params.strokes);
    despeckle_alpha(&mut alpha, &protected_keep, w, h);

    let pre_feather_alpha = alpha.clone();
    if params.decontaminate {
        refine_defringe_and_unmix(
            &mut rgba,
            &mut alpha,
            &pre_feather_alpha,
            &protected_keep,
            detected_bg_rgb,
            true,
        );
    }
    remove_tiny_islands(&mut alpha, &protected_keep, w, h);
    feather_alpha_inward(&mut alpha, &protected_keep, w, h, params.edge_softness);

    let mut fg_count = 0usize;
    for (i, px) in rgba.pixels_mut().enumerate() {
        let orig_a = px[3] as f32 / 255.0;
        let mask_a = alpha[i] as f32 / 255.0;
        let final_a = (orig_a * mask_a).clamp(0.0, 1.0);
        let a_u8 = (final_a * 255.0).round() as u8;
        if a_u8 >= 128 {
            fg_count += 1;
        }

        if let Some([out_r, out_g, out_b]) = params.output_bg_rgb {
            let nr = (px[0] as f32 * final_a + out_r as f32 * (1.0 - final_a))
                .round()
                .clamp(0.0, 255.0) as u8;
            let ng = (px[1] as f32 * final_a + out_g as f32 * (1.0 - final_a))
                .round()
                .clamp(0.0, 255.0) as u8;
            let nb = (px[2] as f32 * final_a + out_b as f32 * (1.0 - final_a))
                .round()
                .clamp(0.0, 255.0) as u8;
            *px = Rgba([nr, ng, nb, 255]);
        } else {
            px[3] = a_u8;
        }
    }

    let fg_pct = (fg_count as f32 / total as f32) * 100.0;
    (rgba, detected_bg_rgb, fg_pct)
}

pub fn remove_background_preview(
    src: &Path,
    params: &BgRemoveParams,
) -> Result<BgRemovePreview, EditorError> {
    let t0 = Instant::now();
    let mut img = image::open(src).map_err(|e| EditorError::Failed(e.to_string()))?;

    let max_dim = params.max_preview_dim.unwrap_or(900).clamp(256, 4096);
    let (ow, oh) = img.dimensions();
    if ow > max_dim || oh > max_dim {
        img = img.resize(max_dim, max_dim, image::imageops::FilterType::Triangle);
    }

    let (out_rgba, detected_bg_rgb, foreground_percent) = run_bg_remove_pipeline(img, params);
    let (width, height) = out_rgba.dimensions();

    let mut png_bytes = Vec::new();
    DynamicImage::ImageRgba8(out_rgba)
        .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .map_err(|e| EditorError::Failed(e.to_string()))?;

    Ok(BgRemovePreview {
        png_base64: encode_base64(&png_bytes),
        width,
        height,
        foreground_percent,
        detected_bg_rgb,
        elapsed_ms: t0.elapsed().as_millis() as u64,
    })
}

pub fn remove_background_and_save(
    src: &Path,
    dst: &Path,
    params: &BgRemoveParams,
) -> Result<BgRemoveSaveReport, EditorError> {
    let t0 = Instant::now();
    let img = image::open(src).map_err(|e| EditorError::Failed(e.to_string()))?;
    let (out_rgba, detected_bg_rgb, foreground_percent) = run_bg_remove_pipeline(img, params);
    let (width, height) = out_rgba.dimensions();

    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }

    let ext = dst
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "png".into());

    let out_dyn = DynamicImage::ImageRgba8(out_rgba);
    match ext.as_str() {
        "jpg" | "jpeg" => {
            let mut rgb_buf = out_dyn.to_rgba8();
            let [bg_r, bg_g, bg_b] = params.output_bg_rgb.unwrap_or([255, 255, 255]);
            for px in rgb_buf.pixels_mut() {
                let a = px[3] as f32 / 255.0;
                px[0] = (px[0] as f32 * a + bg_r as f32 * (1.0 - a)).round() as u8;
                px[1] = (px[1] as f32 * a + bg_g as f32 * (1.0 - a)).round() as u8;
                px[2] = (px[2] as f32 * a + bg_b as f32 * (1.0 - a)).round() as u8;
                px[3] = 255;
            }
            let mut buf = Vec::new();
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 94);
            enc.encode_image(&DynamicImage::ImageRgba8(rgb_buf).to_rgb8())
                .map_err(|e| EditorError::Failed(e.to_string()))?;
            fs::write(dst, buf)?;
        }
        "webp" => out_dyn
            .save_with_format(dst, ImageFormat::WebP)
            .map_err(|e| EditorError::Failed(e.to_string()))?,
        "bmp" => out_dyn
            .save_with_format(dst, ImageFormat::Bmp)
            .map_err(|e| EditorError::Failed(e.to_string()))?,
        "tiff" | "tif" => out_dyn
            .save_with_format(dst, ImageFormat::Tiff)
            .map_err(|e| EditorError::Failed(e.to_string()))?,
        _ => out_dyn
            .save_with_format(dst, ImageFormat::Png)
            .map_err(|e| EditorError::Failed(e.to_string()))?,
    }

    Ok(BgRemoveSaveReport {
        output_path: dst.display().to_string(),
        width,
        height,
        foreground_percent,
        detected_bg_rgb,
        elapsed_ms: t0.elapsed().as_millis() as u64,
        metadata_stripped: params.strip_metadata,
    })
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((input.len() + 2) / 3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_auto_smart_preserves_subject_and_interior() {
        let mut img = RgbaImage::from_pixel(64, 64, Rgba([242, 245, 248, 255]));
        for y in 16..48 {
            for x in 16..48 {
                img.put_pixel(x, y, Rgba([22, 92, 198, 255]));
            }
        }
        for y in 26..38 {
            for x in 26..38 {
                img.put_pixel(x, y, Rgba([242, 245, 248, 255]));
            }
        }

        let params = BgRemoveParams {
            mode: BgRemoveMode::AutoSmart,
            sensitivity: 30.0,
            edge_softness: 0.0,
            connected_only: true,
            decontaminate: false,
            ..Default::default()
        };
        let (out, _, _) = run_bg_remove_pipeline(DynamicImage::ImageRgba8(img), &params);
        assert_eq!(out.get_pixel(2, 2)[3], 0);
        assert_eq!(out.get_pixel(20, 20)[3], 255);
        assert_eq!(out.get_pixel(32, 32)[3], 255);
    }

    #[test]
    fn test_document_signature_removes_paper() {
        let mut img = RgbaImage::from_pixel(48, 48, Rgba([235, 232, 226, 255]));
        for y in 20..28 {
            for x in 10..38 {
                img.put_pixel(x, y, Rgba([18, 28, 72, 255]));
            }
        }
        let params = BgRemoveParams {
            mode: BgRemoveMode::DocumentSignature,
            sensitivity: 35.0,
            edge_softness: 0.0,
            ..Default::default()
        };
        let (out, _, _) = run_bg_remove_pipeline(DynamicImage::ImageRgba8(img), &params);
        assert_eq!(out.get_pixel(4, 4)[3], 0);
        assert_eq!(out.get_pixel(24, 24)[3], 255);
    }

    #[test]
    fn test_chroma_solid_replacement() {
        let mut img = RgbaImage::from_pixel(40, 40, Rgba([25, 195, 65, 255]));
        for y in 12..28 {
            for x in 12..28 {
                img.put_pixel(x, y, Rgba([190, 145, 120, 255]));
            }
        }
        let params = BgRemoveParams {
            mode: BgRemoveMode::ChromaColor,
            sample_rgb: Some([25, 195, 65]),
            output_bg_rgb: Some([219, 21, 20]),
            sensitivity: 35.0,
            edge_softness: 0.0,
            ..Default::default()
        };
        let (out, _, _) = run_bg_remove_pipeline(DynamicImage::ImageRgba8(img), &params);
        assert_eq!(*out.get_pixel(2, 2), Rgba([219, 21, 20, 255]));
        assert_eq!(out.get_pixel(20, 20)[3], 255);
    }

    #[test]
    fn test_brush_keep_and_erase_strokes() {
        let mut img = RgbaImage::from_pixel(64, 64, Rgba([250, 250, 250, 255]));
        for y in 16..48 {
            for x in 16..48 {
                img.put_pixel(x, y, Rgba([20, 80, 190, 255]));
            }
        }
        let params = BgRemoveParams {
            mode: BgRemoveMode::AutoSmart,
            sensitivity: 30.0,
            edge_softness: 0.0,
            decontaminate: false,
            strokes: vec![
                BgBrushStroke {
                    kind: "erase".into(),
                    radius: 0.08,
                    points: vec![[0.5, 0.5]],
                },
                BgBrushStroke {
                    kind: "keep".into(),
                    radius: 0.08,
                    points: vec![[0.05, 0.05]],
                },
            ],
            ..Default::default()
        };
        let (out, _, _) = run_bg_remove_pipeline(DynamicImage::ImageRgba8(img), &params);
        assert_eq!(out.get_pixel(32, 32)[3], 0);
        assert_eq!(out.get_pixel(3, 3)[3], 255);
    }

    #[test]
    fn test_defringe_removes_white_halo_on_antialiased_edge() {
        let mut img = RgbaImage::from_pixel(40, 40, Rgba([255, 255, 255, 255]));
        for y in 10..30 {
            for x in 10..30 {
                img.put_pixel(x, y, Rgba([20, 20, 20, 255]));
            }
        }
        for y in 10..30 {
            img.put_pixel(9, y, Rgba([235, 235, 235, 255]));
        }
        let params = BgRemoveParams {
            mode: BgRemoveMode::AutoSmart,
            sensitivity: 12.0,
            edge_softness: 0.0,
            decontaminate: true,
            ..Default::default()
        };
        let (out, _, _) = run_bg_remove_pipeline(DynamicImage::ImageRgba8(img), &params);
        assert_eq!(out.get_pixel(9, 20)[3], 0);
        assert_eq!(out.get_pixel(15, 20)[3], 255);
    }

    #[test]
    fn test_pale_skin_with_thin_outline_preserved() {
        // White background [255,255,255], thin 1px warm outline [175,130,105], pale skin [250,222,204]
        let mut img = RgbaImage::from_pixel(48, 48, Rgba([255, 255, 255, 255]));
        for y in 12..36 {
            for x in 12..36 {
                let on_border = x == 12 || x == 35 || y == 12 || y == 35;
                let px = if on_border {
                    Rgba([175, 130, 105, 255])
                } else {
                    Rgba([250, 222, 204, 255])
                };
                img.put_pixel(x, y, px);
            }
        }
        let params = BgRemoveParams {
            mode: BgRemoveMode::AutoSmart,
            sensitivity: 32.0,
            edge_softness: 1.0,
            decontaminate: true,
            ..Default::default()
        };
        let (out, _, _) = run_bg_remove_pipeline(DynamicImage::ImageRgba8(img), &params);
        assert_eq!(out.get_pixel(4, 4)[3], 0, "outer white background should be removed");
        assert_eq!(out.get_pixel(24, 24)[3], 255, "pale skin inside thin outline must stay opaque");
        assert!(out.get_pixel(24, 24)[0] > 230, "pale skin must not be darkened");
    }

    #[test]
    fn test_rim_lit_pale_skin_no_outline_preserved() {
        // White background [255,255,255] directly touching pale skin [252,224,205] with NO dark outline
        let mut img = RgbaImage::from_pixel(48, 48, Rgba([255, 255, 255, 255]));
        for y in 12..36 {
            for x in 12..36 {
                img.put_pixel(x, y, Rgba([252, 224, 205, 255]));
            }
        }
        let params = BgRemoveParams {
            mode: BgRemoveMode::AutoSmart,
            sensitivity: 32.0,
            edge_softness: 1.0,
            decontaminate: true,
            ..Default::default()
        };
        let (out, _, _) = run_bg_remove_pipeline(DynamicImage::ImageRgba8(img), &params);
        assert_eq!(out.get_pixel(4, 4)[3], 0, "outer white background should be removed");
        assert_eq!(out.get_pixel(24, 24)[3], 255, "rim-lit pale skin without outline must stay opaque");
        assert!(out.get_pixel(24, 24)[0] > 235, "pale skin must not be darkened");
    }

    #[test]
    fn test_high_sensitivity_and_softness_preserves_pale_skin_and_leg_highlights() {
        // Reproduces anime leg next to dark skirt + thin outline + bright knee highlight on white bg
        let mut img = RgbaImage::from_pixel(64, 64, Rgba([255, 255, 255, 255]));
        for y in 12..24 {
            for x in 18..46 {
                img.put_pixel(x, y, Rgba([46, 44, 52, 255])); // dark skirt above leg
            }
        }
        for y in 24..54 {
            for x in 24..40 {
                let on_edge = x == 24 || x == 39 || y == 53;
                let px = if on_edge {
                    Rgba([118, 82, 64, 255]) // thin 1px outline
                } else if (28..35).contains(&x) && (32..42).contains(&y) {
                    Rgba([253, 236, 224, 255]) // bright knee/shin highlight
                } else {
                    Rgba([250, 222, 204, 255]) // pale skin
                };
                img.put_pixel(x, y, px);
            }
        }
        let params = BgRemoveParams {
            mode: BgRemoveMode::AutoSmart,
            sensitivity: 100.0,
            edge_softness: 5.0,
            connected_only: true,
            decontaminate: true,
            ..Default::default()
        };
        let (out, _, _) = run_bg_remove_pipeline(DynamicImage::ImageRgba8(img), &params);
        assert_eq!(out.get_pixel(6, 6)[3], 0, "outer white background should be removed");
        let skin = *out.get_pixel(26, 36);
        let highlight = *out.get_pixel(31, 37);
        assert_eq!(skin[3], 255, "pale skin must stay opaque even at sensitivity 100");
        assert_eq!(highlight[3], 255, "knee/shin highlight must stay opaque even at sensitivity 100");
        assert!(skin[0] > 235 && skin[1] > 205 && skin[2] > 190, "skin must not turn muddy brown/black: {skin:?}");
        assert!(highlight[0] > 240 && highlight[1] > 220 && highlight[2] > 210, "highlight must stay bright: {highlight:?}");
    }

    #[test]
    fn test_rim_lit_skin_next_to_dark_garment_no_muddy_stain() {
        // White bg + 2px soft transition into rim-lit skin touching dark garment, no outline
        let mut img = RgbaImage::from_pixel(56, 56, Rgba([255, 255, 255, 255]));
        for y in 14..24 {
            for x in 18..38 {
                img.put_pixel(x, y, Rgba([38, 34, 38, 255]));
            }
        }
        for y in 24..44 {
            for x in 20..36 {
                let px = if x == 20 || x == 35 {
                    Rgba([253, 239, 229, 255]) // 1px soft rim transition
                } else {
                    Rgba([251, 224, 206, 255])
                };
                img.put_pixel(x, y, px);
            }
        }
        let params = BgRemoveParams {
            mode: BgRemoveMode::AutoSmart,
            sensitivity: 90.0,
            edge_softness: 3.0,
            connected_only: true,
            decontaminate: true,
            ..Default::default()
        };
        let (out, _, _) = run_bg_remove_pipeline(DynamicImage::ImageRgba8(img), &params);
        assert_eq!(out.get_pixel(4, 4)[3], 0);
        let p = *out.get_pixel(28, 30);
        assert!(p[3] >= 250, "rim-lit skin must stay opaque, got alpha {}", p[3]);
        assert!(p[0] > 235 && p[1] > 205, "skin must not have muddy dark stain: {p:?}");
    }

    #[test]
    fn test_border_foreground_corner_does_not_corrupt_bg_clusters() {
        // White background with saturated orange coat touching bottom corners (~12% of border)
        let mut img = RgbaImage::from_pixel(64, 64, Rgba([255, 255, 255, 255]));
        for y in 40..64 {
            for x in 0..14 {
                img.put_pixel(x, y, Rgba([205, 92, 22, 255]));
            }
        }
        let params = BgRemoveParams {
            mode: BgRemoveMode::AutoSmart,
            sensitivity: 32.0,
            edge_softness: 0.0,
            decontaminate: false,
            ..Default::default()
        };
        let (out, detected_bg, _) = run_bg_remove_pipeline(DynamicImage::ImageRgba8(img), &params);
        assert!(detected_bg[0] > 245 && detected_bg[1] > 245 && detected_bg[2] > 245);
        assert_eq!(out.get_pixel(5, 55)[3], 255, "orange coat touching border must not be treated as background");
    }

    #[test]
    fn test_antialiased_red_hair_halo_decontaminated_at_default_sensitivity() {
        // White bg + red hair [215, 38, 46] + 1px 25%-hair/75%-white halo pixel [245, 200, 202]
        let mut img = RgbaImage::from_pixel(48, 48, Rgba([255, 255, 255, 255]));
        for y in 12..36 {
            for x in 14..34 {
                img.put_pixel(x, y, Rgba([215, 38, 46, 255]));
            }
        }
        for y in 12..36 {
            img.put_pixel(13, y, Rgba([245, 200, 202, 255]));
        }
        let params = BgRemoveParams {
            mode: BgRemoveMode::AutoSmart,
            sensitivity: 32.0,
            edge_softness: 1.0,
            decontaminate: true,
            ..Default::default()
        };
        let (out, _, _) = run_bg_remove_pipeline(DynamicImage::ImageRgba8(img), &params);
        let halo = *out.get_pixel(13, 24);
        assert!(halo[3] <= 90, "halo alpha should drop to match ~25% coverage, got {}", halo[3]);
        assert!(halo[0] > halo[1] + 90, "halo RGB should be decontaminated toward red hair, got {halo:?}");
        assert_eq!(out.get_pixel(24, 24)[3], 255);
    }

    #[test]
    fn test_pinched_diagonal_hair_gap_cleared_and_2ring_jpeg_halo_removed() {
        // White bg, red hair strands forming a 1px diagonal-pinched white wedge + 2px JPEG halo + cheek skin
        let mut img = RgbaImage::from_pixel(128, 128, Rgba([255, 255, 255, 255]));
        // Main head hair block + cheek skin
        for y in 20..80 {
            for x in 20..70 {
                img.put_pixel(x, y, Rgba([215, 38, 46, 255]));
            }
        }
        // Cheek skin next to hair
        for y in 50..75 {
            for x in 32..56 {
                img.put_pixel(x, y, Rgba([250, 222, 204, 255]));
            }
        }
        // 2-ring JPEG halo outside left hair edge (x=18 outer, x=19 inner halo)
        for y in 22..78 {
            img.put_pixel(18, y, Rgba([248, 228, 228, 255]));
            img.put_pixel(19, y, Rgba([238, 175, 175, 255]));
        }
        // Ponytail with a white wedge at x=75..85, y=35..55 pinched by a 1px diagonal JPEG bridge at (84, 34)/(85, 35)
        for y in 26..36 {
            for x in 70..94 {
                img.put_pixel(x, y, Rgba([215, 38, 46, 255]));
            }
        }
        for y in 54..66 {
            for x in 70..92 {
                img.put_pixel(x, y, Rgba([215, 38, 46, 255]));
            }
        }
        // Pinched 1px pinkish JPEG tips on right opening of wedge (leaving diagonal 1px white/pink opening)
        for y in 36..54 {
            if y != 44 && y != 45 {
                img.put_pixel(88, y, Rgba([244, 224, 224, 255]));
            }
        }
        img.put_pixel(88, 44, Rgba([249, 236, 236, 255]));
        img.put_pixel(87, 45, Rgba([249, 236, 236, 255]));
        // Detached 4x3 smudge outside at top-left
        for y in 8..11 {
            for x in 8..12 {
                img.put_pixel(x, y, Rgba([180, 145, 130, 255]));
            }
        }

        let params = BgRemoveParams {
            mode: BgRemoveMode::AutoSmart,
            sensitivity: 32.0,
            edge_softness: 1.0,
            connected_only: true,
            decontaminate: true,
            ..Default::default()
        };
        let (out, _, _) = run_bg_remove_pipeline(DynamicImage::ImageRgba8(img), &params);

        // 2-ring JPEG halo removed / unmixed
        assert_eq!(out.get_pixel(18, 40)[3], 0, "outer 2-ring JPEG halo must be completely removed");
        let ring1 = *out.get_pixel(19, 40);
        assert!(ring1[3] <= 125 && ring1[0] > ring1[1] + 90, "inner JPEG halo must drop alpha & decontaminate to red, got {ring1:?}");

        // Wedge between ponytail hair strands cleared
        assert_eq!(out.get_pixel(78, 45)[3], 0, "white wedge between ponytail strands must be cleared");

        // Cheek skin next to red hair untouched
        let cheek = *out.get_pixel(33, 60);
        assert_eq!(cheek[3], 255, "cheek skin next to red hair must stay opaque");
        assert!(cheek[0] > 240 && cheek[1] > 210, "cheek skin must not be darkened or tinted: {cheek:?}");

        // Detached 4x3 smudge removed
        assert_eq!(out.get_pixel(9, 9)[3], 0, "detached tiny smudge outside head must be removed");
    }
}
