// GENERATED from schema/arm.capnp by codegen.py - do not edit

// Build with pyo3 when crate available; Python mirror gen/arm.py runs proof.
use pyo3::prelude::*;
#[pyfunction] fn encode_arm(seq:u64, epoch:u64, door:u16, name:&str, payload:&[u8]) -> PyResult<Vec<u8>> {
    let d = crate::arm::Door::from_u16(door).ok_or_else(|| pyo3::exceptions::PyValueError::new_err("bad door"))?;
    Ok(crate::arm::encode(&crate::arm::Arm{seq,epoch,door:d,name:name.into(),payload:payload.to_vec(),sha256:[0;32]}))
}
#[pymodule] fn rt_arm(m:&Bound<'_,PyModule>)->PyResult<()>{ m.add_function(wrap_pyfunction!(encode_arm,m)?) }
