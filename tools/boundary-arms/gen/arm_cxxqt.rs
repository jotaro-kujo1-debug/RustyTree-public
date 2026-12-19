// GENERATED from schema/arm.capnp by codegen.py - do not edit

// Build with cxx-qt when Qt dev present; not compiled in container proof.
#[cxx_qt::bridge]
mod ffi {
    unsafe extern "C++" { include!("arm_qt.h"); type ArmCarrier; }
    extern "RustQt" {
        #[qobject] #[qml_element] type ArmBridge = super::ArmBridgeRust;
        #[qinvokable] fn send_arm(self: Pin<&mut ArmBridge>, door: u16, name: &QString) -> bool;
    }
}
