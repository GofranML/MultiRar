use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use image::{imageops::FilterType, DynamicImage, RgbaImage};
use rten::{Dimension, Model, ModelOptions};
use rten_tensor::prelude::*;
use rten_tensor::Tensor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BgAiArch {
    /// U2-Netp / Silueta / IS-Net style [1, 3, H, W] with ImageNet mean/std normalization.
    U2NetLike,
    /// MODNet style [1, 3, H, W] with dynamic multiples-of-32 dims and [-1, 1] normalization.
    ModNet,
}

struct LoadedBgModel {
    model: Model,
    arch: BgAiArch,
    fixed_hw: Option<(u32, u32)>,
    model_path: PathBuf,
}

struct CachedMask {
    key: String,
    width: u32,
    height: u32,
    probs: Vec<f32>,
}

static MODEL_CACHE: OnceLock<Mutex<Option<Arc<LoadedBgModel>>>> = OnceLock::new();
static MASK_CACHE: OnceLock<Mutex<Option<CachedMask>>> = OnceLock::new();

fn model_slot() -> &'static Mutex<Option<Arc<LoadedBgModel>>> {
    MODEL_CACHE.get_or_init(|| Mutex::new(None))
}

fn mask_slot() -> &'static Mutex<Option<CachedMask>> {
    MASK_CACHE.get_or_init(|| Mutex::new(None))
}

/// Resolves the background-removal RTen model path from standard asset directories.
pub fn find_bg_model_path(explicit_dir: Option<&Path>) -> Option<PathBuf> {
    let candidates_names = [
        "bg-remove.rten",
        "bg-segmentation.rten",
        "silueta.rten",
        "modnet.rten",
        "u2netp.rten",
    ];
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = explicit_dir {
        dirs.push(d.to_path_buf());
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.join("assets").join("models"));
            dirs.push(dir.join("models"));
        }
    }
    dirs.push(PathBuf::from("assets/models"));
    dirs.push(PathBuf::from("../../assets/models"));

    for dir in dirs {
        for name in candidates_names {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn inspect_model_arch(model: &Model, path: &Path) -> (BgAiArch, Option<(u32, u32)>) {
    let fname = path
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let fixed_hw = model
        .input_ids()
        .first()
        .and_then(|&id| model.node_info(id))
        .and_then(|info| info.shape())
        .and_then(|shape| {
            if shape.len() == 4 {
                match (&shape[2], &shape[3]) {
                    (Dimension::Fixed(h), Dimension::Fixed(w)) if *h >= 64 && *w >= 64 => {
                        Some((*w as u32, *h as u32))
                    }
                    _ => None,
                }
            } else {
                None
            }
        });

    let arch = if fname.contains("modnet") || fixed_hw.is_none() {
        BgAiArch::ModNet
    } else {
        BgAiArch::U2NetLike
    };

    (arch, fixed_hw)
}

fn load_or_get_model(model_path: &Path) -> Result<Arc<LoadedBgModel>, String> {
    let mut guard = model_slot().lock().map_err(|e| e.to_string())?;
    if let Some(ref existing) = *guard {
        if existing.model_path == model_path {
            return Ok(existing.clone());
        }
    }
    let mut opts = ModelOptions::with_all_ops();
    opts.enable_optimization(true);
    let model = opts.load_file(model_path).map_err(|e| e.to_string())?;
    let (arch, fixed_hw) = inspect_model_arch(&model, model_path);
    let loaded = Arc::new(LoadedBgModel {
        model,
        arch,
        fixed_hw,
        model_path: model_path.to_path_buf(),
    });
    *guard = Some(loaded.clone());
    Ok(loaded)
}

fn choose_modnet_dims(w: u32, h: u32) -> (u32, u32) {
    let ref_size = 512.0f32;
    let wf = w.max(1) as f32;
    let hf = h.max(1) as f32;
    let (rw, rh) = if wf.max(hf) < ref_size && wf.min(hf) >= 256.0 {
        (wf, hf)
    } else if wf >= hf {
        let scale = ref_size / hf.min(wf);
        let max_scale = (640.0 / wf.max(hf)).min(scale);
        (wf * max_scale, hf * max_scale)
    } else {
        let scale = ref_size / wf.min(hf);
        let max_scale = (640.0 / wf.max(hf)).min(scale);
        (wf * max_scale, hf * max_scale)
    };
    let mw = (((rw / 32.0).round() as u32).max(1) * 32).clamp(128, 640);
    let mh = (((rh / 32.0).round() as u32).max(1) * 32).clamp(128, 640);
    (mw, mh)
}

pub fn infer_ai_mask_with_model(
    rgba: &RgbaImage,
    model_path: &Path,
) -> Result<(Vec<f32>, BgAiArch), String> {
    let loaded = load_or_get_model(model_path)?;
    let (orig_w, orig_h) = rgba.dimensions();
    if orig_w == 0 || orig_h == 0 {
        return Ok((Vec::new(), loaded.arch));
    }

    let (mw, mh) = match loaded.fixed_hw {
        Some((w, h)) => (w, h),
        None => choose_modnet_dims(orig_w, orig_h),
    };

    let resized = DynamicImage::ImageRgba8(rgba.clone()).resize_exact(mw, mh, FilterType::CatmullRom);
    let rgb = resized.to_rgb8();
    let raw = rgb.as_raw();
    let plane = (mw * mh) as usize;
    let mut input_data = vec![0.0f32; 3 * plane];

    match loaded.arch {
        BgAiArch::U2NetLike => {
            const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
            const STD: [f32; 3] = [0.229, 0.224, 0.225];
            for i in 0..plane {
                let r = raw[i * 3] as f32 / 255.0;
                let g = raw[i * 3 + 1] as f32 / 255.0;
                let b = raw[i * 3 + 2] as f32 / 255.0;
                input_data[i] = (r - MEAN[0]) / STD[0];
                input_data[plane + i] = (g - MEAN[1]) / STD[1];
                input_data[2 * plane + i] = (b - MEAN[2]) / STD[2];
            }
        }
        BgAiArch::ModNet => {
            for i in 0..plane {
                let r = raw[i * 3] as f32 / 127.5 - 1.0;
                let g = raw[i * 3 + 1] as f32 / 127.5 - 1.0;
                let b = raw[i * 3 + 2] as f32 / 127.5 - 1.0;
                input_data[i] = r;
                input_data[plane + i] = g;
                input_data[2 * plane + i] = b;
            }
        }
    }

    let input_tensor = Tensor::from_data(&[1, 3, mh as usize, mw as usize], input_data);
    let out_val = loaded
        .model
        .run_one(input_tensor.into(), None)
        .map_err(|e| format!("RTen inference failed: {e}"))?;
    let out_tensor: Tensor<f32> = out_val
        .try_into()
        .map_err(|e| format!("Unexpected RTen output tensor type: {e}"))?;
    let out_slice = out_tensor
        .data()
        .ok_or_else(|| "Output tensor is not contiguous".to_string())?;
    if out_slice.len() < plane {
        return Err(format!(
            "Output tensor len {} smaller than expected {}",
            out_slice.len(),
            plane
        ));
    }

    let low_res: Vec<f32> = out_slice[..plane]
        .iter()
        .map(|&v| v.clamp(0.0, 1.0))
        .collect();

    Ok((bilinear_upsample(&low_res, mw as usize, mh as usize, orig_w as usize, orig_h as usize), loaded.arch))
}

/// Computes or retrieves a cached foreground probability map in [0.0, 1.0] for `rgba`.
pub fn predict_foreground_probs(
    rgba: &RgbaImage,
    cache_key: Option<&str>,
    model_dir: Option<&Path>,
) -> Option<Vec<f32>> {
    let (w, h) = rgba.dimensions();
    if let Some(key) = cache_key {
        if let Ok(guard) = mask_slot().lock() {
            if let Some(ref c) = *guard {
                if c.key == key && c.width == w && c.height == h {
                    return Some(c.probs.clone());
                }
            }
        }
    }

    let model_path = find_bg_model_path(model_dir)?;
    let (probs, _arch) = infer_ai_mask_with_model(rgba, &model_path).ok()?;

    if let Some(key) = cache_key {
        if let Ok(mut guard) = mask_slot().lock() {
            *guard = Some(CachedMask {
                key: key.to_string(),
                width: w,
                height: h,
                probs: probs.clone(),
            });
        }
    }

    Some(probs)
}

fn bilinear_upsample(src: &[f32], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<f32> {
    if sw == dw && sh == dh {
        return src.to_vec();
    }
    let mut dst = vec![0.0f32; dw * dh];
    let sx_scale = sw as f32 / dw.max(1) as f32;
    let sy_scale = sh as f32 / dh.max(1) as f32;

    for dy in 0..dh {
        let fy = ((dy as f32 + 0.5) * sy_scale - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let wy = fy - y0 as f32;
        let row0 = y0 * sw;
        let row1 = y1 * sw;

        for dx in 0..dw {
            let fx = ((dx as f32 + 0.5) * sx_scale - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let wx = fx - x0 as f32;

            let v00 = src[row0 + x0];
            let v10 = src[row0 + x1];
            let v01 = src[row1 + x0];
            let v11 = src[row1 + x1];
            let top = v00 * (1.0 - wx) + v10 * wx;
            let bot = v01 * (1.0 - wx) + v11 * wx;
            dst[dy * dw + dx] = (top * (1.0 - wy) + bot * wy).clamp(0.0, 1.0);
        }
    }
    dst
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    #[ignore]
    fn bench_rten_bg_models_on_scratch() {
        let scratch = Path::new(r"C:\Users\epann\.gemini\antigravity-cli\brain\73998c83-18db-4bf4-a9d7-d1dfb784fa77\scratch");
        let img = image::open(scratch.join("test_anime_clean.png")).unwrap().to_rgba8();
        let (w, h) = img.dimensions();

        for name in ["u2netp", "modnet", "silueta"] {
            let mp = scratch.join(format!("{name}.rten"));
            let t0 = Instant::now();
            let (probs, arch) = infer_ai_mask_with_model(&img, &mp).expect("inference ok");
            let dt = t0.elapsed().as_millis();
            println!("{name} ({arch:?}) elapsed: {dt} ms, len: {}", probs.len());

            let mut out = image::GrayImage::new(w, h);
            for (i, p) in out.pixels_mut().enumerate() {
                p[0] = (probs[i] * 255.0).round().clamp(0.0, 255.0) as u8;
            }
            out.save(scratch.join(format!("mask_{name}.png"))).unwrap();
        }
    }
}
