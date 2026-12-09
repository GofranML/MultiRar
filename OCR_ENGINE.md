# Multi Rar OCR Engine

Implemented in `crates/multirar-ocr/src/lib.rs` as an independent Rust subsystem built on `ocrs` + `rten` (Rayon multithreaded CPU inference) using openly licensed offline models stored in `assets/models/` (`text-detection.rten`, `text-recognition.rten`).

## 1. Architecture & Comparison Notes
Inspired by the long-document layout/tiling lessons of `baidu/Unlimited-OCR` (and Unlimited-OCR 2's sliding-window memory boundedness), Multi Rar implements its own 11-stage pure-Rust pipeline without copying third-party code or claiming superiority without benchmark proof:

1. **Decoding**: Image decoding (`image`) or multi-page PDF image/text extraction (`lopdf`).
2. **Upscaling**: Catmull-Rom upscaling for low-resolution captures (`< 600px` wide or `< 200px` tall).
3. **Luminance Normalization**: Histogram contrast stretching on grayscale luminance.
4. **Denoising**: 3x3 median edge-preserving filter (`median_denoise_3x3`).
5. **Deskew**: Horizontal projection-profile variance search across `[-5.0°, +5.0°]` in `0.5°` steps followed by bilinear rotation correction.
6. **Dynamic Overlapping Tiling**: Images larger than `2200px` are partitioned into `1600x1600` tiles with `160px` overlap and IoU deduplication (`> 0.45`).
7. **Text Detection**: Neural word bounding-box detection (`OcrEngine::detect_words`).
8. **Text Recognition**: Line grouping and character sequence decoding (`OcrEngine::recognize_text`) with confidence values.
9. **XY-Cut & Table Reconstruction**: Band grouping separates paragraph text, short headings, and multi-column table rows (horizontal gap `> 35px`) into structured `OcrLayoutBlock`s.
10. **Bounded Page-Window Orchestration**: Long PDFs process in configurable `page_window_size = 2` batches to bound peak RAM.
11. **Multi-Format Export**: `TXT`, `Markdown`, `HTML`, `DOCX` (with real Word tables), `XLSX`, and **Searchable PDF** (source page raster + invisible `3 Tr` positioned text layer).

## 2. Evaluation Metrics
`compute_cer_wer()` computes exact Levenshtein **Character Error Rate (CER)** and **Word Error Rate (WER)** against ground-truth text.
