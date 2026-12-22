// SPDX-License-Identifier: 0BSD
//! Shared graphics module admission policy. The host still validates every output frame.
use wasmparser::{Encoding, ExternalKind, Parser, Payload, ValType};
use wasmparser::{Validator, WasmFeatures};

pub fn admit(bytes: &[u8]) -> Result<(), &'static str> {
    if !(8..=64 * 1024).contains(&bytes.len()) {
        return Err("module byte budget");
    }
    {
        let invalid = |_| "invalid portable graphics Wasm";
        let features =
            WasmFeatures::WASM2.difference(WasmFeatures::SIMD | WasmFeatures::RELAXED_SIMD);
        Validator::new_with_features(features)
            .validate_all(bytes)
            .map_err(invalid)?;
    }
    let mut memory = false;
    let mut types = Vec::new();
    let mut functions = Vec::new();
    let mut memory_exported = false;
    let mut expected = [None; 3];
    for section in Parser::new(0).parse_all(bytes) {
        match section.map_err(|_| "invalid portable graphics Wasm")? {
            Payload::Version { encoding, .. } if encoding != Encoding::Module => {
                return Err("expected a core Wasm module");
            }
            Payload::ImportSection(reader) if reader.count() != 0 => {
                return Err("imports are not allowed");
            }
            Payload::TableSection(reader) if reader.count() != 0 => {
                return Err("tables are not allowed");
            }
            Payload::StartSection { .. } => return Err("start functions are not allowed"),
            Payload::MemorySection(reader) => {
                if reader.count() != 1 {
                    return Err("expected one bounded private memory");
                }
                let limits = reader
                    .into_iter()
                    .next()
                    .ok_or("memory is missing")?
                    .map_err(|_| "invalid memory type")?;
                if limits.memory64
                    || limits.shared
                    || limits.page_size_log2.is_some()
                    || limits.maximum.is_none_or(|max| max > 128)
                {
                    return Err("declared memory exceeds 8 MiB or is not bounded private memory");
                }
                memory = true;
            }
            Payload::TypeSection(reader) => {
                for ty in reader.into_iter_err_on_gc_types() {
                    types.push(ty.map_err(|_| "invalid graphics type")?);
                }
            }
            Payload::FunctionSection(reader) => {
                for index in reader {
                    functions.push(index.map_err(|_| "invalid drawing function")?);
                }
            }
            Payload::ExportSection(reader) => {
                for export in reader {
                    let export = export.map_err(|_| "invalid graphics export")?;
                    let slot = match export.name {
                        "input_ptr" => 0,
                        "output_ptr" => 1,
                        "draw" => 2,
                        "memory" if export.kind == ExternalKind::Memory && export.index == 0 => {
                            memory_exported = true;
                            continue;
                        }
                        _ => continue,
                    };
                    if export.kind != ExternalKind::Func {
                        return Err("invalid drawing interface");
                    }
                    expected[slot] = Some(export.index);
                }
            }
            _ => {}
        }
    }
    if !memory || !memory_exported {
        return Err("one bounded private memory must be exported");
    }
    for (n, index) in expected.into_iter().enumerate() {
        let index = index.ok_or("missing drawing function")? as usize;
        let function = functions.get(index).ok_or("invalid drawing interface")?;
        let signature = types
            .get(*function as usize)
            .ok_or("invalid drawing interface")?;
        let params = if n == 2 { &[ValType::I32][..] } else { &[][..] };
        if signature.params() != params || signature.results() != [ValType::I32] {
            return Err("invalid drawing interface");
        }
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn graphics_preflight(bytes: &[u8]) -> Result<(), String> {
    admit(bytes).map_err(str::to_owned)
}

/// # Safety
/// The caller must supply a readable buffer of len bytes.
#[cfg(not(target_arch = "wasm32"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ow_admit(ptr: *const u8, len: usize) -> i32 {
    if ptr.is_null() || !(8..=65536).contains(&len) {
        return 0;
    }
    i32::from(admit(unsafe { core::slice::from_raw_parts(ptr, len) }).is_ok())
}
