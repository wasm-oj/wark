use anyhow::Result as AnyResult;
use fvm_wasm_instrument::gas_metering::{self, GAS_COUNTER_NAME, InstructionCost, Operator, Rules};
#[cfg(target_arch = "wasm32")]
use js_sys::{BigInt, Object, Reflect, WebAssembly};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsValue;
#[cfg(not(target_arch = "wasm32"))]
use wasmer::Value;
use wasmer::{AsStoreMut, Global, Imports};
#[cfg(target_arch = "wasm32")]
use wasmer::{GlobalType, Mutability, Type, js::AsJs};

const METERING_MODULE: &str = "wark_metering_v1";

#[derive(Debug, Default)]
struct WeightedRules;

impl Rules for WeightedRules {
    fn instruction_cost(&self, instruction: &Operator) -> AnyResult<InstructionCost> {
        Ok(InstructionCost::Fixed(weighted_instruction_cost(
            instruction,
        )))
    }

    fn gas_charge_cost(&self) -> u64 {
        0
    }

    fn linear_calc_cost(&self) -> u64 {
        0
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum CostPoints {
    Remaining(u64),
    Exhausted,
}

#[derive(Clone, Debug)]
pub struct MeterState {
    #[cfg(not(target_arch = "wasm32"))]
    gas_counter: Global,
    #[cfg(target_arch = "wasm32")]
    gas_counter: WebMeterGlobal,
}

#[cfg(target_arch = "wasm32")]
#[derive(Clone, Debug)]
struct WebMeterGlobal {
    wasm_global: Global,
    js_global: WebAssembly::Global,
}

pub fn instrument_wasm(wasm: &[u8]) -> Result<Box<[u8]>, String> {
    let rules = WeightedRules;
    gas_metering::inject(wasm, &rules, METERING_MODULE)
        .map(|bytes| bytes.into_boxed_slice())
        .map_err(|err| format!("failed to inject metering into wasm module: {err}"))
}

fn weighted_instruction_cost(operator: &Operator) -> u64 {
    let opcode = format!("{operator:?}");
    let opcode = opcode.split_whitespace().next().unwrap_or("UNKNOWN");
    weighted_opcode_cost(opcode)
}

fn weighted_opcode_cost(opcode: &str) -> u64 {
    match opcode {
        "LocalGet" | "Return" | "Unreachable" | "Nop" | "Drop" | "Try" => 0,
        "LocalSet" | "LocalTee" | "GlobalGet" => 1,
        "GlobalSet" => 2,
        "F32Load" | "F64Load" | "I32Load" | "I64Load" | "I32Load8S" | "I32Load8U"
        | "I32Load16S" | "I32Load16U" | "I64Load8S" | "I64Load8U" | "I64Load16S" | "I64Load16U"
        | "I64Load32S" | "I64Load32U" => 1,
        "I32AtomicLoad" | "I32AtomicLoad8U" | "I32AtomicLoad16U" | "I64AtomicLoad"
        | "I64AtomicLoad8U" | "I64AtomicLoad16U" | "I64AtomicLoad32U" => 11,
        "F32Store" | "F64Store" | "I32Store" | "I64Store" | "I32Store8" | "I32Store16"
        | "I64Store8" | "I64Store16" | "I64Store32" => 2,
        "I32AtomicStore" | "I32AtomicStore8" | "I32AtomicStore16" | "I64AtomicStore"
        | "I64AtomicStore8" | "I64AtomicStore16" | "I64AtomicStore32" => 12,
        "F32Const" | "F64Const" | "I32Const" | "I64Const" => 1,
        "F32ConvertI32S" | "F32ConvertI32U" | "F32ConvertI64S" | "F32ConvertI64U"
        | "F64ConvertI32S" | "F64ConvertI32U" | "F64ConvertI64S" | "F64ConvertI64U"
        | "I32ReinterpretF32" | "I64ReinterpretF64" | "F32ReinterpretI32" | "F64ReinterpretI64"
        | "I32WrapI64" | "I32Extend8S" | "I32Extend16S" | "I64Extend8S" | "I64Extend16S"
        | "I64Extend32S" | "I64ExtendI32U" | "I64ExtendI32S" | "F32Trunc" | "F64Trunc"
        | "I32TruncF32S" | "I32TruncF32U" | "I32TruncF64S" | "I32TruncF64U" | "I32TruncSatF32S"
        | "I32TruncSatF32U" | "I32TruncSatF64S" | "I32TruncSatF64U" | "I64TruncF32S"
        | "I64TruncF32U" | "I64TruncF64S" | "I64TruncF64U" | "I64TruncSatF32S"
        | "I64TruncSatF32U" | "I64TruncSatF64S" | "I64TruncSatF64U" | "F32DemoteF64"
        | "F64PromoteF32" | "I32Popcnt" | "I64Popcnt" | "I32Clz" | "I32Ctz" | "I64Clz"
        | "I64Ctz" | "F32Neg" | "F64Neg" | "F32Abs" | "F64Abs" | "F32Ceil" | "F64Ceil"
        | "F32Floor" | "F64Floor" | "F32Nearest" | "F64Nearest" | "I32Eqz" | "I64Eqz" => 1,
        "F32Sqrt" | "F64Sqrt" => 2,
        "F32x4Splat"
        | "F64x2Splat"
        | "I16x8Splat"
        | "I32x4Splat"
        | "I64x2Splat"
        | "I8x16Splat"
        | "V128Not"
        | "V128AnyTrue"
        | "F32x4Abs"
        | "F32x4Neg"
        | "F32x4Sqrt"
        | "F32x4Ceil"
        | "F32x4Floor"
        | "F32x4Trunc"
        | "F32x4Nearest"
        | "F64x2Abs"
        | "F64x2Neg"
        | "F64x2Sqrt"
        | "F64x2Ceil"
        | "F64x2Floor"
        | "F64x2Trunc"
        | "F64x2Nearest"
        | "I8x16Abs"
        | "I8x16Neg"
        | "I8x16AllTrue"
        | "I8x16Bitmask"
        | "I8x16Popcnt"
        | "I16x8Abs"
        | "I16x8Neg"
        | "I16x8AllTrue"
        | "I16x8Bitmask"
        | "I32x4Abs"
        | "I32x4Neg"
        | "I32x4AllTrue"
        | "I32x4Bitmask"
        | "I64x2Abs"
        | "I64x2Neg"
        | "I64x2AllTrue"
        | "I64x2Bitmask"
        | "F32x4ConvertI32x4S"
        | "F32x4ConvertI32x4U"
        | "I32x4TruncSatF32x4S"
        | "I32x4TruncSatF32x4U"
        | "F64x2ConvertLowI32x4S"
        | "F64x2ConvertLowI32x4U"
        | "I32x4TruncSatF64x2SZero"
        | "I32x4TruncSatF64x2UZero"
        | "I16x8ExtAddPairwiseI8x16S"
        | "I16x8ExtAddPairwiseI8x16U"
        | "I32x4ExtAddPairwiseI16x8S"
        | "I32x4ExtAddPairwiseI16x8U"
        | "I16x8ExtendHighI8x16S"
        | "I16x8ExtendLowI8x16S"
        | "I16x8ExtendHighI8x16U"
        | "I16x8ExtendLowI8x16U"
        | "I32x4ExtendHighI16x8S"
        | "I32x4ExtendLowI16x8S"
        | "I32x4ExtendHighI16x8U"
        | "I32x4ExtendLowI16x8U"
        | "I64x2ExtendHighI32x4S"
        | "I64x2ExtendLowI32x4S"
        | "I64x2ExtendHighI32x4U"
        | "I64x2ExtendLowI32x4U"
        | "F32x4DemoteF64x2Zero"
        | "F64x2PromoteLowF32x4"
        | "I32x4RelaxedTruncF32x4S"
        | "I32x4RelaxedTruncF32x4U"
        | "I32x4RelaxedTruncF64x2SZero"
        | "I32x4RelaxedTruncF64x2UZero" => 1,
        "I32Add" | "I32Sub" | "I64Add" | "I64Sub" | "F32Add" | "F32Sub" | "F64Add" | "F64Sub" => 1,
        "I32Mul" | "I64Mul" | "F32Mul" | "F64Mul" => 2,
        "I32DivS" | "I32DivU" | "I32RemS" | "I32RemU" | "I64DivS" | "I64DivU" | "I64RemS"
        | "I64RemU" | "F32Div" | "F64Div" => 3,
        "I32And" | "I32Or" | "I32Xor" | "I32Shl" | "I32ShrS" | "I32ShrU" | "I32Rotl"
        | "I32Rotr" | "I64And" | "I64Or" | "I64Xor" | "I64Shl" | "I64ShrS" | "I64ShrU"
        | "I64Rotl" | "I64Rotr" => 1,
        "F32Copysign" | "F64Copysign" => 1,
        "F32Min" | "F32Max" | "F64Min" | "F64Max" => 1,
        "I32Eq" | "I32Ne" | "I32LtS" | "I32LtU" | "I32LeS" | "I32LeU" | "I32GtS" | "I32GtU"
        | "I32GeS" | "I32GeU" | "I64Eq" | "I64Ne" | "I64LtS" | "I64LtU" | "I64LeS" | "I64LeU"
        | "I64GtS" | "I64GtU" | "I64GeS" | "I64GeU" | "F32Eq" | "F32Ne" | "F32Lt" | "F32Le"
        | "F32Gt" | "F32Ge" | "F64Eq" | "F64Ne" | "F64Lt" | "F64Le" | "F64Gt" | "F64Ge" => 1,
        "Block" | "Loop" | "If" | "Else" | "End" | "Br" | "BrIf" | "BrTable" | "Select"
        | "TypedSelect" => 1,
        "MemoryGrow" | "MemorySize" => 1,
        "MemoryInit" | "MemoryCopy" | "MemoryFill" => 6,
        "Call" => 4,
        "CallIndirect" | "CallRef" => 6,
        "DataDrop" => 5,
        "Throw" => 100,
        _ => 1000,
    }
}

pub fn attach_metering_import(
    store: &mut impl AsStoreMut,
    imports: &mut Imports,
    budget: u64,
) -> Result<MeterState, String> {
    let budget = i64::try_from(budget)
        .map_err(|_| format!("budget {budget} exceeds metering range (i64::MAX)"))?;

    #[cfg(not(target_arch = "wasm32"))]
    {
        let gas_counter = Global::new_mut(store, Value::I64(budget));
        imports.define(METERING_MODULE, GAS_COUNTER_NAME, gas_counter.clone());
        Ok(MeterState { gas_counter })
    }

    #[cfg(target_arch = "wasm32")]
    {
        let gas_counter = create_web_meter_global(store, budget)?;
        imports.define(
            METERING_MODULE,
            GAS_COUNTER_NAME,
            gas_counter.wasm_global.clone(),
        );
        Ok(MeterState { gas_counter })
    }
}

pub fn get_remaining_points(
    store: &mut impl AsStoreMut,
    meter_state: &MeterState,
) -> Result<CostPoints, String> {
    #[cfg(not(target_arch = "wasm32"))]
    let Some(value) = meter_state.gas_counter.get(store).i64() else {
        return Err("gas counter global has wrong type".to_string());
    };

    #[cfg(target_arch = "wasm32")]
    let value = {
        let _ = store;
        let raw = meter_state.gas_counter.js_global.value();
        if raw.is_bigint() {
            let bigint = BigInt::from(raw);
            i64::try_from(bigint)
                .map_err(|_| "gas counter value is out of i64 range".to_string())?
        } else {
            return Err("gas counter global has wrong JS type (expected BigInt)".to_string());
        }
    };

    if value < 0 {
        return Ok(CostPoints::Exhausted);
    }

    Ok(CostPoints::Remaining(value as u64))
}

#[cfg(target_arch = "wasm32")]
fn create_web_meter_global(
    store: &mut impl AsStoreMut,
    budget: i64,
) -> Result<WebMeterGlobal, String> {
    let descriptor = Object::new();
    Reflect::set(
        &descriptor,
        &JsValue::from_str("value"),
        &JsValue::from_str("i64"),
    )
    .map_err(js_error)?;
    Reflect::set(
        &descriptor,
        &JsValue::from_str("mutable"),
        &JsValue::from_bool(true),
    )
    .map_err(js_error)?;

    let js_budget = JsValue::from(BigInt::from(budget));
    let js_global = WebAssembly::Global::new(&descriptor, &js_budget).map_err(js_error)?;

    let global_type = GlobalType {
        mutability: Mutability::Var,
        ty: Type::I64,
    };
    let wasm_global =
        <Global as AsJs>::from_jsvalue(store, &global_type, &js_global.clone().into())
            .map_err(|err| format!("failed to convert JS metering global: {err:?}"))?;

    Ok(WebMeterGlobal {
        wasm_global,
        js_global,
    })
}

#[cfg(target_arch = "wasm32")]
fn js_error(error: JsValue) -> String {
    format!("{error:?}")
}

#[cfg(test)]
mod tests {
    use super::{METERING_MODULE, instrument_wasm, weighted_opcode_cost};
    use fvm_wasm_instrument::gas_metering::GAS_COUNTER_NAME;
    use wasmer::wasmparser::{Parser, Payload, TypeRef, ValType};

    #[test]
    fn metering_instrumentation_adds_gas_counter_import() {
        let wasm = wat::parse_str(
            r#"(module
                (memory (export "memory") 1)
                (func (export "_start"))
            )"#,
        )
        .expect("fixture wat should compile");

        let metered = instrument_wasm(&wasm).expect("metering instrumentation should succeed");

        let mut found_metering_import = false;
        for payload in Parser::new(0).parse_all(&metered) {
            let payload = payload.expect("metered module should decode");
            if let Payload::ImportSection(section) = payload {
                for import in section.into_imports() {
                    let import = import.expect("import should decode");
                    if import.module == METERING_MODULE && import.name == GAS_COUNTER_NAME {
                        match import.ty {
                            TypeRef::Global(global) => {
                                assert_eq!(global.content_type, ValType::I64);
                                assert!(global.mutable);
                            }
                            other => panic!("expected global import, got {other:?}"),
                        }
                        found_metering_import = true;
                    }
                }
            }
        }

        assert!(found_metering_import, "metering import must exist");
    }

    #[test]
    fn instrumentation_rejects_invalid_wasm() {
        let err = instrument_wasm(&[0, 1, 2, 3]).expect_err("invalid wasm must be rejected");
        assert!(err.contains("failed to inject metering into wasm module"));
    }

    #[test]
    fn weighted_opcode_cost_matches_policy() {
        assert_eq!(weighted_opcode_cost("LocalGet"), 0);
        assert_eq!(weighted_opcode_cost("I32Add"), 1);
        assert_eq!(weighted_opcode_cost("I32Mul"), 2);
        assert_eq!(weighted_opcode_cost("I32DivS"), 3);
        assert_eq!(weighted_opcode_cost("MemoryCopy"), 6);
        assert_eq!(weighted_opcode_cost("Throw"), 100);
        assert_eq!(weighted_opcode_cost("SomeFutureOpcode"), 1000);
    }
}
