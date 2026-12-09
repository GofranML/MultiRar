//! GFN Flow Transform — Experimental Navier-Stokes Inspired Reversible Lifting Module
//!
//! IMPORTANT: This is strictly an experimental compression preprocessing research module.
//! It is NEVER a cryptographic primitive and MUST NOT replace AES-256-GCM, XChaCha20-Poly1305,
//! or Argon2id in the GFN security path.

use serde::{Deserialize, Serialize};
use std::time::Instant;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct FlowParams {
    /// Fixed-point viscosity coefficient (scaled by 256). Controls diffusive smoothing predictor.
    pub viscosity_q8: i32,
    /// Fixed-point nonlinear advection coefficient (scaled by 256). Controls convective term u * du/dx.
    pub advection_q8: i32,
    /// Fixed-point pressure-gradient / damping step (scaled by 256).
    pub dt_q8: i32,
}

impl Default for FlowParams {
    fn default() -> Self {
        Self {
            viscosity_q8: 96, // nu = 0.375
            advection_q8: 32, // c = 0.125
            dt_q8: 64,        // dt = 0.25
        }
    }
}

/// Causal integer Navier-Stokes inspired predictor over previously decoded bytes (u_{i-3}, u_{i-2}, u_{i-1}).
/// Because prediction at index `i` depends strictly on indices `< i` and maps deterministically to `u8`,
/// forward & inverse transforms satisfy: `inverse(forward(x)) == x` bit-for-bit for ALL byte sequences.
#[inline]
fn causal_flow_predictor(hist: &[u8], i: usize, p: FlowParams) -> u8 {
    if i == 0 {
        return 0;
    }
    let u1 = hist[i - 1] as i32;
    if i == 1 {
        return u1 as u8;
    }
    let u2 = hist[i - 2] as i32;
    let u3 = if i >= 3 { hist[i - 3] as i32 } else { u2 };

    // Discrete backward spatial derivatives:
    // du/dx ~= u1 - u2
    // d^2u/dx^2 ~= u1 - 2*u2 + u3
    let grad = u1 - u2;
    let laplacian = u1 - 2 * u2 + u3;

    // Nonlinear advection term: -(c * (u1 / 256) * grad)
    let advection_term = -(p.advection_q8 * u1 * grad) >> 16;
    // Viscous diffusion term: +nu * laplacian
    let diffusion_term = (p.viscosity_q8 * laplacian) >> 8;

    let delta = ((advection_term + diffusion_term) * p.dt_q8) >> 8;
    let pred = (u1 + delta).clamp(0, 255);
    pred as u8
}

/// 1D Causal Reversible Flow Transform (Forward): r_i = (u_i - P(u_{<i})) mod 256.
pub fn forward_1d(input: &[u8], params: FlowParams) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    for i in 0..input.len() {
        let pred = causal_flow_predictor(input, i, params);
        out.push(input[i].wrapping_sub(pred));
    }
    out
}

/// 1D Causal Reversible Flow Transform (Inverse): u_i = (r_i + P(u_{<i})) mod 256.
pub fn inverse_1d(residual: &[u8], params: FlowParams) -> Vec<u8> {
    let mut out = Vec::with_capacity(residual.len());
    for i in 0..residual.len() {
        let pred = causal_flow_predictor(&out, i, params);
        out.push(residual[i].wrapping_add(pred));
    }
    out
}

/// 2D Reversible Raster Flow Transform over a row-major byte grid of width `stride`.
pub fn forward_2d(input: &[u8], stride: usize, params: FlowParams) -> Vec<u8> {
    if stride == 0 {
        return forward_1d(input, params);
    }
    let mut out = Vec::with_capacity(input.len());
    for i in 0..input.len() {
        let pred = causal_flow_predictor_2d(input, i, stride, params);
        out.push(input[i].wrapping_sub(pred));
    }
    out
}

pub fn inverse_2d(residual: &[u8], stride: usize, params: FlowParams) -> Vec<u8> {
    if stride == 0 {
        return inverse_1d(residual, params);
    }
    let mut out = Vec::with_capacity(residual.len());
    for i in 0..residual.len() {
        let pred = causal_flow_predictor_2d(&out, i, stride, params);
        out.push(residual[i].wrapping_add(pred));
    }
    out
}

#[inline]
fn causal_flow_predictor_2d(buf: &[u8], i: usize, stride: usize, p: FlowParams) -> u8 {
    let x = i % stride;
    let y = i / stride;
    let left = if x > 0 { buf[i - 1] as i32 } else { 0 };
    let up = if y > 0 { buf[i - stride] as i32 } else { left };
    let up_left = if x > 0 && y > 0 { buf[i - stride - 1] as i32 } else { left };

    // Paeth-like geometric base + discrete advection-diffusion correction
    let base = left + up - up_left;
    let lap = (left - base) + (up - base);
    let adv = -((p.advection_q8 * base * (left - up)) >> 16);
    let diff = (p.viscosity_q8 * lap) >> 8;
    let pred = (base + (((adv + diff) * p.dt_q8) >> 8)).clamp(0, 255);
    pred as u8
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowExperimentReport {
    pub sample_name: String,
    pub original_bytes: usize,
    pub raw_zstd_bytes: usize,
    pub delta_zstd_bytes: usize,
    pub flow_1d_zstd_bytes: usize,
    pub flow_2d_zstd_bytes: usize,
    pub raw_entropy_bpb: f64,
    pub flow_1d_entropy_bpb: f64,
    pub flow_1d_roundtrip_exact: bool,
    pub flow_2d_roundtrip_exact: bool,
    pub flow_forward_ms: f64,
    pub recommendation: String,
}

pub fn shannon_entropy_bpb(data: &[u8]) -> f64 {
    if data.is_empty() {
        return 0.0;
    }
    let mut counts = [0usize; 256];
    for &b in data {
        counts[b as usize] += 1;
    }
    let n = data.len() as f64;
    let mut h = 0.0;
    for c in counts {
        if c > 0 {
            let p = c as f64 / n;
            h -= p * p.log2();
        }
    }
    h
}

/// Runs a controlled experiment comparing Raw+Zstd, Simple Delta+Zstd, Flow1D+Zstd, and Flow2D+Zstd.
pub fn run_flow_experiment(sample_name: &str, data: &[u8], stride_2d: usize) -> FlowExperimentReport {
    let params = FlowParams::default();
    let t0 = Instant::now();
    let f1 = forward_1d(data, params);
    let flow_forward_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let r1 = inverse_1d(&f1, params);
    let flow_1d_roundtrip_exact = r1 == data;

    let f2 = forward_2d(data, stride_2d, params);
    let r2 = inverse_2d(&f2, stride_2d, params);
    let flow_2d_roundtrip_exact = r2 == data;

    let delta: Vec<u8> = data
        .iter()
        .enumerate()
        .map(|(i, &b)| if i == 0 { b } else { b.wrapping_sub(data[i - 1]) })
        .collect();

    let raw_zstd_bytes = zstd::bulk::compress(data, 6).map(|v| v.len()).unwrap_or(data.len());
    let delta_zstd_bytes = zstd::bulk::compress(&delta, 6).map(|v| v.len()).unwrap_or(data.len());
    let flow_1d_zstd_bytes = zstd::bulk::compress(&f1, 6).map(|v| v.len()).unwrap_or(data.len());
    let flow_2d_zstd_bytes = zstd::bulk::compress(&f2, 6).map(|v| v.len()).unwrap_or(data.len());

    let best = raw_zstd_bytes
        .min(delta_zstd_bytes)
        .min(flow_1d_zstd_bytes)
        .min(flow_2d_zstd_bytes);

    let recommendation = if flow_2d_zstd_bytes == best && flow_2d_zstd_bytes < raw_zstd_bytes {
        "Flow2D improved Zstd output on this structured spatial data".to_string()
    } else if flow_1d_zstd_bytes == best && flow_1d_zstd_bytes < raw_zstd_bytes {
        "Flow1D improved Zstd output on this smooth sequential signal".to_string()
    } else if delta_zstd_bytes <= flow_1d_zstd_bytes && delta_zstd_bytes < raw_zstd_bytes {
        "Simple Delta matched or outperformed Flow1D on this corpus".to_string()
    } else {
        "Raw Zstd outperformed Flow transforms on this data (text/high-entropy)".to_string()
    };

    FlowExperimentReport {
        sample_name: sample_name.to_string(),
        original_bytes: data.len(),
        raw_zstd_bytes,
        delta_zstd_bytes,
        flow_1d_zstd_bytes,
        flow_2d_zstd_bytes,
        raw_entropy_bpb: shannon_entropy_bpb(data),
        flow_1d_entropy_bpb: shannon_entropy_bpb(&f1),
        flow_1d_roundtrip_exact,
        flow_2d_roundtrip_exact,
        flow_forward_ms,
        recommendation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_1d_and_2d_are_100_percent_bit_exact_reversible() {
        let params = FlowParams::default();
        // Random-looking, constant, sawtooth, and extreme edge bytes (0, 255)
        let mut corpus = Vec::with_capacity(4096);
        for i in 0..4096u32 {
            let val = ((i.wrapping_mul(1664525).wrapping_add(1013904223)) >> 16) as u8;
            corpus.push(val);
        }
        corpus.extend_from_slice(&[0u8; 64]);
        corpus.extend_from_slice(&[255u8; 64]);

        let t1 = forward_1d(&corpus, params);
        assert_eq!(inverse_1d(&t1, params), corpus);

        let t2 = forward_2d(&corpus, 64, params);
        assert_eq!(inverse_2d(&t2, 64, params), corpus);
    }

    #[test]
    fn smooth_gradient_gains_compression_under_flow_transform() {
        // 2D smooth gradient 128x128 (simulating continuous physical/image field)
        let mut field = Vec::with_capacity(128 * 128);
        for y in 0..128 {
            for x in 0..128 {
                let v = ((x * 2 + y * 3) & 0xFF) as u8;
                field.push(v);
            }
        }
        let rep = run_flow_experiment("smooth_2d_gradient", &field, 128);
        assert!(rep.flow_1d_roundtrip_exact);
        assert!(rep.flow_2d_roundtrip_exact);
        assert!(rep.flow_2d_zstd_bytes <= rep.raw_zstd_bytes);
    }
}
