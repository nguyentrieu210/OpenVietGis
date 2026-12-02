//! CubeCL raster display kernel. It operates on a bounded, already-authorized
//! sample, never on a file path or authoritative raster values.
use crate::Result;
use cubecl::{device::WgpuDeviceKind, prelude::*};

#[cube(launch)]
fn normalize(input: &[f32], output: &mut [f32], low: f32, span: f32) {
    if ABSOLUTE_POS < output.len() {
        let v = (input[ABSOLUTE_POS] - low) / span;
        output[ABSOLUTE_POS] = if v < 0.0_f32 {
            0.0_f32
        } else if v > 1.0_f32 {
            1.0_f32
        } else {
            v
        };
    }
}

pub struct RasterStretch {
    pub samples: Vec<Option<f32>>,
    pub used_gpu: bool,
}

/// Display-only f32 normalization; nodata remains null. The caller retains
/// original values and georeferencing. A missing, lost or failing GPU yields
/// the CPU result with `used_gpu: false`; only invalid input is an error.
pub fn stretch_preview(values: &[Option<f32>]) -> Result<RasterStretch> {
    if values.is_empty()
        || values.len() > 262_144
        || values.iter().flatten().any(|v| !v.is_finite())
    {
        return Err("CUBECL_INPUT_LIMIT");
    }
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for &v in values.iter().flatten() {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if !lo.is_finite() || lo == hi {
        return Ok(RasterStretch {
            samples: values.iter().map(|v| v.map(|_| 0.0)).collect(),
            used_gpu: false,
        });
    }
    if hi - lo < f32::MIN_POSITIVE {
        return Ok(stretch_cpu(values, lo, hi));
    }
    // Device setup can panic, and a lost device stays poisoned in CubeCL.
    Ok(std::panic::catch_unwind(|| stretch_gpu(values, lo, hi))
        .unwrap_or(Err("CUBECL_RUNTIME"))
        .unwrap_or_else(|code| {
            eprintln!("{code}: raster display stretch is using the CPU");
            stretch_cpu(values, lo, hi)
        }))
}

fn stretch_cpu(values: &[Option<f32>], lo: f32, hi: f32) -> RasterStretch {
    let low = f64::from(lo);
    let span = f64::from(hi) - low;
    RasterStretch {
        samples: values
            .iter()
            .map(|v| v.map(|x| ((f64::from(x) - low) / span) as f32))
            .collect(),
        used_gpu: false,
    }
}

fn stretch_gpu(values: &[Option<f32>], lo: f32, hi: f32) -> Result<RasterStretch> {
    // A shader can lower division to a reciprocal and multiplication. Scale
    // extreme ranges by an exact power of two so that reciprocal stays normal
    // on devices that flush subnormal values to zero.
    let scale = if hi - lo > f32::MIN_POSITIVE.recip() {
        f32::EPSILON
    } else {
        1.0
    };
    let low = lo * scale;
    let span = hi * scale - low;
    let input: Vec<f32> = values.iter().map(|v| v.unwrap_or(lo) * scale).collect();
    let len = input.len();
    // Use the same Windows backend as the CAD preview. Restrict selection to
    // physical GPU adapters so a software WGPU device is not reported as
    // hardware acceleration.
    #[cfg(target_os = "windows")]
    let select = cubecl::Device::dx12;
    #[cfg(not(target_os = "windows"))]
    let select = cubecl::Device::wgpu;
    let device = select(WgpuDeviceKind::DiscreteGpu(0))
        .or_else(|_| select(WgpuDeviceKind::IntegratedGpu(0)))
        .map_err(|_| "CUBECL_GPU_UNAVAILABLE")?;
    let client = device.client();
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
        low,
        span,
    );
    let bytes = client.read_one(out_handle).map_err(|_| "CUBECL_READBACK")?;
    let output = f32::from_bytes(&bytes);
    if output.len() != len
        || output
            .iter()
            .any(|v| !v.is_finite() || *v < 0.0 || *v > 1.0)
    {
        return Err("CUBECL_OUTPUT");
    }
    Ok(RasterStretch {
        samples: values
            .iter()
            .zip(output)
            .map(|(v, x)| v.map(|_| *x))
            .collect(),
        used_gpu: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_and_nodata_samples_do_not_use_a_device() {
        let result = stretch_preview(&[None, Some(17.0), Some(17.0)]).unwrap();
        assert!(!result.used_gpu);
        assert_eq!(result.samples, [None, Some(0.0), Some(0.0)]);

        let result = stretch_preview(&[None, None]).unwrap();
        assert!(!result.used_gpu);
        assert_eq!(result.samples, [None, None]);
    }

    #[test]
    fn subnormal_range_is_normalized_without_device_flush_to_zero() {
        let result = stretch_preview(&[
            Some(0.0),
            Some(f32::from_bits(1)),
            Some(f32::from_bits(2)),
            None,
        ])
        .unwrap();
        assert!(!result.used_gpu);
        assert_eq!(result.samples, [Some(0.0), Some(0.5), Some(1.0), None]);
    }

    #[test]
    #[ignore = "requires a real WGPU compute adapter"]
    fn hardware_stretch_matches_cpu_for_close_and_overflowing_ranges() {
        let center = 100_000.0_f32;
        let neighbor = f32::from_bits(center.to_bits() + 1);
        let upper = f32::from_bits(center.to_bits() + 2);
        for values in [
            [Some(center), Some(neighbor), Some(upper), None],
            [Some(-f32::MAX), Some(0.0), Some(f32::MAX), None],
        ] {
            let lo = f64::from(values[0].unwrap());
            let hi = f64::from(values[2].unwrap());
            let result = stretch_preview(&values).unwrap();
            assert!(result.used_gpu);
            for (actual, expected) in result.samples.into_iter().zip(values) {
                match (actual, expected) {
                    (Some(actual), Some(value)) => {
                        let expected = (f64::from(value) - lo) / (hi - lo);
                        assert!(
                            (f64::from(actual) - expected).abs() < 1e-6,
                            "input={value} range=[{lo}, {hi}] GPU={actual} CPU={expected}"
                        );
                    }
                    (None, None) => {}
                    _ => panic!("nodata mask changed"),
                }
            }
        }
    }
}
