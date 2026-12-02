//! CubeCL raster display kernel. It operates on a bounded, already-authorized
//! sample, never on a file path or authoritative raster values.
use crate::Result;
use cubecl::prelude::*;

#[cube(launch)]
fn normalize(input: &[f32], output: &mut [f32], low: f32, span: f32) {
    if ABSOLUTE_POS < output.len() {
        let v = (input[ABSOLUTE_POS] - low) / span;
        output[ABSOLUTE_POS] = if v < 0.0 { 0.0 } else if v > 1.0 { 1.0 } else { v };
    }
}

/// Display-only f32 normalization; nodata remains null. The caller retains
/// original values and georeferencing. Device setup and read errors fail closed.
pub fn stretch_preview(values: &[Option<f32>]) -> Result<Vec<Option<f32>>> {
    if values.is_empty() || values.len() > 262_144 || values.iter().flatten().any(|v| !v.is_finite()) {
        return Err("CUBECL_INPUT_LIMIT");
    }
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for &v in values.iter().flatten() { lo = lo.min(v); hi = hi.max(v); }
    if !lo.is_finite() { return Ok(vec![None;values.len()]); }
    if lo == hi { return Ok(values.iter().map(|v|v.map(|_|0.0)).collect()); }
    // Scale before subtracting to avoid an overflowing f32 range.
    let scale = f64::from(lo).abs().max(f64::from(hi).abs()).max(1.0);
    let low = (f64::from(lo)/scale) as f32;
    let span = ((f64::from(hi)-f64::from(lo))/scale) as f32;
    if !span.is_finite() || span <= 0.0 { return Err("CUBECL_RANGE"); }
    let input:Vec<f32>=values.iter().map(|v| (f64::from(v.unwrap_or(lo))/scale) as f32).collect();
    let len=input.len();
    let result = std::panic::catch_unwind(|| {
        let client = cubecl::Device::Wgpu(Default::default()).client();
        let in_handle = client.create_from_slice(f32::as_bytes(&input));
        let out_handle = client.empty(len * core::mem::size_of::<f32>());
        // Both handles were allocated for exactly len f32 cells. The checked
        // launch additionally guards each invocation against the output length.
        normalize::launch(
            &client,
            CubeCount::new_1d(len.div_ceil(128) as u32),
            CubeDim::new_1d(128),
            unsafe { BufferArg::from_raw_parts(in_handle.clone(), len) },
            unsafe { BufferArg::from_raw_parts(out_handle.clone(), len) },
            low, span,
        );
        let bytes=client.read_one(out_handle).map_err(|_|"CUBECL_READBACK")?;
        let output=f32::from_bytes(&bytes);
        if output.len()!=len || output.iter().any(|v|!v.is_finite() || *v<0.0 || *v>1.0) {
            return Err("CUBECL_OUTPUT");
        }
        Ok(values.iter().zip(output).map(|(v,x)|v.map(|_|*x)).collect())
    });
    result.map_err(|_|"CUBECL_RUNTIME")?
}
