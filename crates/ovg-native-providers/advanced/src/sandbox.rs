//! Wasmtime evaluation sandbox. No product marketplace caller yet: signed guests
//! are opt-in groundwork and the existing declarative plugin runner remains
//! authoritative.
use crate::Result;
#[cfg(feature = "signed-guest-candidate")]
use ovg_module_sdk::wasm_guest::{AdmittedGuest, GUEST_TIMEOUT_MS};
use std::sync::OnceLock;
#[cfg(feature = "signed-guest-candidate")]
use std::{sync::mpsc, time::Duration};
use wasmtime::{Config, Engine, Instance, Module, Store, StoreLimits, StoreLimitsBuilder};

const MAX_WASM: usize = 64 * 1024;
const MAX_MEMORY: usize = 16 * 1024 * 1024;
const FUEL: u64 = 100_000;
const MAX_WORKSPACE_LAYERS: usize = 4096;
const SCHEMA_FLAGS_OFFSET: usize = MAX_WORKSPACE_LAYERS * 4;
const SCHEMA_FUEL: u64 = 160_000;
#[cfg(feature = "signed-guest-candidate")]
const MAX_GUEST_IO: usize = 64 * 1024;
#[cfg(feature = "signed-guest-candidate")]
const GUEST_FUEL: u64 = 10_000_000;

/// A narrow import-free numeric ABI for qualification only. No WASI, shell,
/// file, network, host objects or tenant credentials. The caller must provide
/// approved synthetic or locally qualified bytecode; no UI/plugin IPC exposes
/// this function.
pub fn evaluate_numeric_candidate(wasm: &[u8], input: i32) -> Result<i32> {
    if wasm.len() > MAX_WASM || !wasm.starts_with(b"\0asm") {
        return Err("SANDBOX_MODULE_LIMIT");
    }
    let mut config = Config::new();
    config.consume_fuel(true);
    // The dependency is built without its threads feature.
    let engine = Engine::new(&config).map_err(|_| "SANDBOX_ENGINE")?;
    let module = Module::new(&engine, wasm).map_err(|_| "SANDBOX_MODULE")?;
    if module.imports().next().is_some() {
        return Err("SANDBOX_IMPORT_DENIED");
    }
    let mut store = Store::new(
        &engine,
        StoreLimitsBuilder::new()
            .memory_size(MAX_MEMORY)
            .instances(1)
            .memories(1)
            .tables(1)
            .table_elements(1024)
            .trap_on_grow_failure(true)
            .build(),
    );
    store.limiter(|limits: &mut StoreLimits| limits);
    store.set_fuel(FUEL).map_err(|_| "SANDBOX_FUEL")?;
    let instance = Instance::new(&mut store, &module, &[]).map_err(|_| "SANDBOX_INSTANTIATION")?;
    let run = instance
        .get_typed_func::<i32, i32>(&mut store, "run")
        .map_err(|_| "SANDBOX_ABI")?;
    run.call(&mut store, input).map_err(|_| "SANDBOX_TRAP")
}

/// Runs one admitted third-party guest. ABI: exported memory `input` and
/// `run(input_len) -> output_len`, both buffers at offset 0. The host builds
/// `input` from data inside `guest.scope()` and treats the output as untrusted.
/// No imports, so no host calls, WASI, files or network.
// shortcut: fuel and the epoch deadline bound execution, not Cranelift
// compilation (only the 64 KiB module cap does); compile in a killable worker
// before a product caller accepts third-party modules.
#[cfg(feature = "signed-guest-candidate")]
pub fn run_signed_guest(guest: AdmittedGuest, input: &[u8]) -> Result<Vec<u8>> {
    if input.len() > MAX_GUEST_IO {
        return Err("SANDBOX_INPUT");
    }
    let mut config = Config::new();
    config.consume_fuel(true);
    config.epoch_interruption(true);
    // One engine per run: an expired deadline cannot trap another invocation.
    let engine = Engine::new(&config).map_err(|_| "SANDBOX_ENGINE")?;
    let module = Module::from_binary(&engine, guest.wasm()).map_err(|_| "SANDBOX_MODULE")?;
    if module.imports().next().is_some() {
        return Err("SANDBOX_IMPORT_DENIED");
    }
    let mut store = Store::new(
        &engine,
        StoreLimitsBuilder::new()
            .memory_size(MAX_MEMORY)
            .instances(1)
            .memories(1)
            .tables(1)
            .table_elements(1024)
            .trap_on_grow_failure(true)
            .build(),
    );
    store.limiter(|limits: &mut StoreLimits| limits);
    store.set_fuel(GUEST_FUEL).map_err(|_| "SANDBOX_FUEL")?;
    store.set_epoch_deadline(1);
    let (done, expired) = mpsc::channel::<()>();
    std::thread::scope(|threads| {
        let engine = &engine;
        threads.spawn(move || {
            let limit = Duration::from_millis(GUEST_TIMEOUT_MS.into());
            if expired.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
                engine.increment_epoch();
            }
        });
        // Instantiation is inside the limits too: a start function runs there.
        let output = call_guest(&mut store, &module, input);
        drop(done);
        output
    })
}

#[cfg(feature = "signed-guest-candidate")]
fn call_guest(store: &mut Store<StoreLimits>, module: &Module, input: &[u8]) -> Result<Vec<u8>> {
    let instance =
        Instance::new(&mut *store, module, &[]).map_err(|_| "SANDBOX_INSTANTIATION")?;
    let memory = instance
        .get_memory(&mut *store, "input")
        .ok_or("SANDBOX_ABI")?;
    memory
        .write(&mut *store, 0, input)
        .map_err(|_| "SANDBOX_INPUT")?;
    let length = instance
        .get_typed_func::<i32, i32>(&mut *store, "run")
        .map_err(|_| "SANDBOX_ABI")?
        .call(&mut *store, input.len() as i32)
        .map_err(|_| "SANDBOX_TRAP")?;
    let length = usize::try_from(length)
        .ok()
        .filter(|&length| length <= MAX_GUEST_IO)
        .ok_or("SANDBOX_OUTPUT")?;
    let output = memory.data(&*store).get(..length).ok_or("SANDBOX_OUTPUT")?;
    Ok(output.to_vec())
}

fn workspace_instance(fuel: u64) -> Result<(Store<StoreLimits>, Instance)> {
    // The first 16 KiB hold up to 4096 little-endian field counts. For schema
    // inspection, -1 means untyped. The guest writes normalized counts back
    // and puts one presence byte per layer at the 16 KiB offset.
    const GUEST: &str = r#"(module
      (memory (export "input") 1 1)
      (func (export "run") (param $n i32) (result i32)
        (local $i i32) (local $sum i32)
        (block $done
          (loop $next
            local.get $i
            local.get $n
            i32.ge_u
            br_if $done
            local.get $sum
            local.get $i
            i32.load8_u
            i32.add
            local.set $sum
            local.get $i
            i32.const 1
            i32.add
            local.set $i
            br $next))
        local.get $sum)
      (func (export "schema") (param $n i32)
        (local $i i32) (local $addr i32) (local $fields i32) (local $typed i32)
        (block $done
          (loop $next
            local.get $i
            local.get $n
            i32.ge_u
            br_if $done
            local.get $i
            i32.const 4
            i32.mul
            local.tee $addr
            i32.load
            local.tee $fields
            i32.const -1
            i32.ne
            local.set $typed
            local.get $addr
            local.get $fields
            i32.const 0
            local.get $typed
            select
            i32.store
            local.get $i
            i32.const 16384
            i32.add
            local.get $typed
            i32.store8
            local.get $i
            i32.const 1
            i32.add
            local.set $i
            br $next))))"#;
    // Only this immutable guest is shared. Each invocation starts with its own
    // store, memory and fuel allowance.
    static MODULE: OnceLock<Result<Module>> = OnceLock::new();
    let module = MODULE
        .get_or_init(|| {
            let mut config = Config::new();
            config.consume_fuel(true);
            let engine = Engine::new(&config).map_err(|_| "SANDBOX_ENGINE")?;
            let module = Module::new(&engine, GUEST.as_bytes()).map_err(|_| "SANDBOX_MODULE")?;
            if module.imports().next().is_some() {
                return Err("SANDBOX_IMPORT_DENIED");
            }
            Ok(module)
        })
        .as_ref()
        .map_err(|error| *error)?;
    let mut store = Store::new(
        module.engine(),
        StoreLimitsBuilder::new()
            .memory_size(65_536)
            .instances(1)
            .memories(1)
            .tables(0)
            .trap_on_grow_failure(true)
            .build(),
    );
    store.limiter(|limits: &mut StoreLimits| limits);
    store.set_fuel(fuel).map_err(|_| "SANDBOX_FUEL")?;
    let instance = Instance::new(&mut store, module, &[]).map_err(|_| "SANDBOX_INSTANTIATION")?;
    Ok((store, instance))
}

/// The trusted, bundled workspace-inspection guest receives only the input
/// required for the selected inspection. The host checks consent and project
/// revision before constructing it. The guest has no host imports.
pub fn workspace_typed_count(flags: &[u8]) -> Result<usize> {
    if flags.len() > MAX_WORKSPACE_LAYERS || flags.iter().any(|&v| v > 1) {
        return Err("SANDBOX_CATALOG_LIMIT");
    }
    let (mut store, instance) = workspace_instance(FUEL)?;
    instance
        .get_memory(&mut store, "input")
        .ok_or("SANDBOX_ABI")?
        .write(&mut store, 0, flags)
        .map_err(|_| "SANDBOX_INPUT")?;
    let run = instance
        .get_typed_func::<i32, i32>(&mut store, "run")
        .map_err(|_| "SANDBOX_ABI")?;
    let result = run
        .call(&mut store, flags.len() as i32)
        .map_err(|_| "SANDBOX_TRAP")?;
    usize::try_from(result)
        .ok()
        .filter(|&value| value <= flags.len())
        .ok_or("SANDBOX_OUTPUT")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorkspaceSchemaLayer {
    pub typed: bool,
    pub fields: usize,
}

pub fn workspace_schema_fields(fields: &[Option<usize>]) -> Result<Vec<WorkspaceSchemaLayer>> {
    if fields.len() > MAX_WORKSPACE_LAYERS {
        return Err("SANDBOX_CATALOG_LIMIT");
    }
    let mut input = Vec::with_capacity(fields.len() * 4);
    for &count in fields {
        let count = match count {
            Some(count) => i32::try_from(count).map_err(|_| "SANDBOX_CATALOG_LIMIT")?,
            None => -1,
        };
        input.extend(count.to_le_bytes());
    }

    let (mut store, instance) = workspace_instance(SCHEMA_FUEL)?;
    let memory = instance
        .get_memory(&mut store, "input")
        .ok_or("SANDBOX_ABI")?;
    memory
        .write(&mut store, 0, &input)
        .map_err(|_| "SANDBOX_INPUT")?;
    instance
        .get_typed_func::<i32, ()>(&mut store, "schema")
        .map_err(|_| "SANDBOX_ABI")?
        .call(&mut store, fields.len() as i32)
        .map_err(|_| "SANDBOX_TRAP")?;

    let output = memory.data(&store);
    let counts = output.get(..input.len()).ok_or("SANDBOX_OUTPUT")?;
    let flags = output
        .get(SCHEMA_FLAGS_OFFSET..SCHEMA_FLAGS_OFFSET + fields.len())
        .ok_or("SANDBOX_OUTPUT")?;
    counts
        .chunks_exact(4)
        .zip(flags)
        .map(|(bytes, flag)| {
            let count = i32::from_le_bytes(bytes.try_into().map_err(|_| "SANDBOX_OUTPUT")?);
            let typed = match (flag, count) {
                (0, 0) => false,
                (1, 0..) => true,
                _ => return Err("SANDBOX_OUTPUT"),
            };
            Ok(WorkspaceSchemaLayer {
                typed,
                fields: count as usize,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wasm(wat: &str) -> Vec<u8> {
        wat::parse_str(wat).unwrap()
    }

    #[test]
    fn bundled_guest_reuses_code_with_an_independent_bounded_store() {
        assert_eq!(workspace_typed_count(&[1; 4096]), Ok(4096));
        assert_eq!(workspace_typed_count(&[0, 1, 0]), Ok(1));
        assert_eq!(workspace_typed_count(&[]), Ok(0));
        assert_eq!(
            workspace_typed_count(&[1; 4097]),
            Err("SANDBOX_CATALOG_LIMIT")
        );
        assert_eq!(workspace_typed_count(&[2]), Err("SANDBOX_CATALOG_LIMIT"));
    }

    #[test]
    fn bundled_schema_preserves_untyped_empty_and_populated_layers() {
        let fields = [None, Some(0), Some(256), None];
        let untyped = WorkspaceSchemaLayer {
            typed: false,
            fields: 0,
        };
        assert_eq!(
            workspace_schema_fields(&fields).unwrap(),
            [
                untyped,
                WorkspaceSchemaLayer {
                    typed: true,
                    fields: 0
                },
                WorkspaceSchemaLayer {
                    typed: true,
                    fields: 256
                },
                untyped,
            ]
        );
        assert_eq!(
            workspace_schema_fields(&[None; 4096]).unwrap(),
            [untyped; 4096]
        );
        assert_eq!(workspace_schema_fields(&[]).unwrap(), []);
        assert_eq!(
            workspace_schema_fields(&[None; 4097]),
            Err("SANDBOX_CATALOG_LIMIT")
        );
        assert_eq!(
            workspace_schema_fields(&[Some(i32::MAX as usize + 1)]),
            Err("SANDBOX_CATALOG_LIMIT")
        );
        assert_eq!(workspace_typed_count(&[0, 1, 0]), Ok(1));
    }

    #[test]
    fn fixed_numeric_abi_and_no_host_imports() {
        let good = wasm(
            r#"(module (func (export "run") (param i32) (result i32) local.get 0 i32.const 2 i32.mul))"#,
        );
        assert_eq!(evaluate_numeric_candidate(&good, 21).unwrap(), 42);
        let imports = wasm(
            r#"(module (import "host" "read" (func)) (func (export "run") (param i32) (result i32) i32.const 0))"#,
        );
        assert_eq!(
            evaluate_numeric_candidate(&imports, 0),
            Err("SANDBOX_IMPORT_DENIED")
        );
    }
    #[test]
    fn rejects_unbounded_fuel_and_memory() {
        let looped = wasm(
            r#"(module (func (export "run") (param i32) (result i32) (loop br 0) i32.const 0))"#,
        );
        assert!(evaluate_numeric_candidate(&looped, 0).is_err());
        let large = wasm(
            r#"(module (memory 257) (func (export "run") (param i32) (result i32) i32.const 0))"#,
        );
        assert!(evaluate_numeric_candidate(&large, 0).is_err());
        assert!(evaluate_numeric_candidate(&vec![0; MAX_WASM + 1], 0).is_err());
    }
}
