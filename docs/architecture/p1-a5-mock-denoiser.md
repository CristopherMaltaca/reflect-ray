# P1-A5 — Mock denoiser

`MockDenoiser` implements a deterministic CPU pass-through for Beauty. The checked API validates non-zero dimensions, checked pixel count, matching Beauty/Albedo/Normals lengths, and finite Beauty values, then returns an owned copy of Beauty. It does not change pixels or infer a model. The legacy `DenoiserBackend::denoise` remains available and delegates to the checked method, returning an empty vector on invalid input for compatibility. Prefer `CheckedDenoiser::denoise_checked` when errors must be handled.

The result owns its vector and input AOVs remain borrowed. OIDN or ONNX Runtime can later implement `CheckedDenoiser`, map provider errors to `DenoiseError`, and keep runtime ownership outside this crate. No GPU, model or daemon integration is included.
