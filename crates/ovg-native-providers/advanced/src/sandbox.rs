//! Wasmtime evaluation sandbox. This is not a marketplace execution entry
//! point: until signed manifest/grant/consent integration is qualified, the
//! product's existing declarative plugin runner remains authoritative.
use crate::Result;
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

#[cfg(test)]
mod tests {
    use super::*;
    fn wasm(wat: &str) -> Vec<u8> {
        wat::parse_str(wat).unwrap()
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
