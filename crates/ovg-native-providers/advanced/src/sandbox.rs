//! Wasmtime evaluation sandbox. This is not a marketplace execution entry
//! point: until signed manifest/grant/consent integration is qualified, the
//! product's existing declarative plugin runner remains authoritative.
use crate::Result;
use std::sync::OnceLock;
use wasmtime::{Config, Engine, Instance, Module, Store, StoreLimits, StoreLimitsBuilder};

const MAX_WASM: usize = 64 * 1024;
const MAX_MEMORY: usize = 16 * 1024 * 1024;
const FUEL: u64 = 100_000;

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

/// The trusted, bundled workspace-inspection guest receives only a byte per
/// layer (0/1 typed schema). The host checks consent and project revision
/// before constructing the input. No arbitrary module, filesystem, network,
/// identity token, or project store is exposed to WebAssembly.
pub fn workspace_typed_count(flags: &[u8]) -> Result<usize> {
    const MAX_LAYERS: usize = 4096;
    if flags.len() > MAX_LAYERS || flags.iter().any(|&v| v > 1) {
        return Err("SANDBOX_CATALOG_LIMIT");
    }
    // The guest memory is exactly one page; host supplies bounded input.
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
        local.get $sum))"#;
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
    store.set_fuel(FUEL).map_err(|_| "SANDBOX_FUEL")?;
    let instance = Instance::new(&mut store, module, &[]).map_err(|_| "SANDBOX_INSTANTIATION")?;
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
