//! Ivy Bridge host constraints: caps + policy + guest framebuffer.
//! Architecture unchanged (guest-owned NTFS, loopback iSCSI/SMB,
//! host Wine/DXVK); Ivy Bridge only tightens budgets and forbids
//! passthrough. No serde: authority links into Wine as a staticlib;
//! topology.toml + scripts/validate-topology.py mirror these rules.
//!
//! Reality on this host class (i7-3770K, 4C/8T, 16GB, GTX 1060):
//! VT-x+EPT+Unrestricted Guest yes; SMAP no (Broadwell+); AVX2 no
//! (Haswell+); VT-d no on K SKU / consumer boards -> no VFIO, guest
//! headless, games on host discrete Vulkan GPU (HD 4000 iGPU has no
//! Vulkan, so it is not a DXVK path). PCID itself exists on Ivy;
//! INVPCID does not, so TLB-flush cost stays: keep guest small.

use crate::automation::QemuConfig;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostCpuCaps {
    pub vendor: String, // "GenuineIntel"
    pub model: String,  // "Ivy Bridge"
    pub vmx: bool,      // required
    pub ept: bool,      // required
    pub unrestricted_guest: bool, // required
    pub smep: bool,     // present on Ivy
    pub smap: bool,     // false on Ivy — allowed, NK must not fail boot
    pub pcid: bool,     // PCID yes on Ivy, INVPCID no — either allowed
    pub avx: bool,      // true on Ivy; host build baseline, no AVX2 flags
    pub avx2: bool,     // false on Ivy — allowed
    pub iommu_vtd: bool, // false expected -> VFIO forbidden
    pub host_cores: u32,
    pub host_threads: u32,
    pub host_ram_mb: u64,
    pub host_discrete_gpu_vulkan: bool, // GTX 1060 on this host
    pub host_gpu_model: String,         // "GTX 1060"
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IvyBridgePolicy {
    pub require_vmx_ept_ug: bool,
    pub allow_missing_smap: bool,
    pub allow_missing_pcid: bool,
    pub allow_missing_avx2: bool,
    pub forbid_vfio_passthrough: bool,
    pub require_host_vulkan_gpu: bool, // DXVK on host
    pub guest_vcpus_min: u32,          // 2
    pub guest_vcpus_max: u32,          // 4
    pub guest_ram_mb_min: u64,         // 4096
    pub guest_ram_mb_max: u64,         // 6144
    pub host_ram_reserve_mb: u64,      // host game/Wine keeps the rest
}

impl IvyBridgePolicy {
    pub fn locked() -> Self {
        Self {
            require_vmx_ept_ug: true,
            allow_missing_smap: true,
            allow_missing_pcid: true,
            allow_missing_avx2: true,
            forbid_vfio_passthrough: true,
            require_host_vulkan_gpu: true,
            guest_vcpus_min: 2,
            guest_vcpus_max: 4,
            guest_ram_mb_min: 4096,
            guest_ram_mb_max: 6144,
            // 16GB host: guest max 6GB leaves >=10GB host reserve.
            host_ram_reserve_mb: 10240,
        }
    }

    pub fn validate(&self, caps: &HostCpuCaps) -> Result<(), &'static str> {
        if self.require_vmx_ept_ug && !(caps.vmx && caps.ept && caps.unrestricted_guest) {
            return Err("Ivy Bridge KVM requires VT-x + EPT + Unrestricted Guest");
        }
        if !self.allow_missing_smap && !caps.smap {
            return Err("SMAP absent on Ivy Bridge but policy forbids missing");
        }
        if !self.allow_missing_pcid && !caps.pcid {
            return Err("PCID absent but policy forbids missing");
        }
        if !self.allow_missing_avx2 && !caps.avx2 {
            return Err("AVX2 absent on Ivy Bridge but policy forbids missing");
        }
        if !caps.avx {
            return Err("AVX required (host Wine/DXVK baseline)");
        }
        if !caps.iommu_vtd && !self.forbid_vfio_passthrough {
            return Err("no VT-d/IOMMU: VFIO/passthrough must be forbidden");
        }
        if self.require_host_vulkan_gpu && !caps.host_discrete_gpu_vulkan {
            return Err("HD 4000 iGPU has no Vulkan: host DXVK requires discrete Vulkan GPU");
        }
        if caps.host_cores < 4 || caps.host_threads < 4 {
            return Err("Ivy Bridge host too small for Wine game + NK/Win10 guest");
        }
        if caps.host_ram_mb < 16384 {
            return Err("16GB minimum; 24-32GB preferred for game + Win10 guest");
        }
        if self.guest_vcpus_min < 2
            || self.guest_vcpus_max > 4
            || self.guest_vcpus_min > self.guest_vcpus_max
        {
            return Err("guest vCPUs must be within 2-4 on Ivy Bridge");
        }
        if self.guest_vcpus_max >= caps.host_threads {
            return Err("leave host threads for Wine/game; guest vCPUs too high");
        }
        if self.guest_ram_mb_min < 4096
            || self.guest_ram_mb_max > 6144
            || self.guest_ram_mb_min > self.guest_ram_mb_max
        {
            return Err("guest RAM must be within 4-6GB on Ivy Bridge");
        }
        let usable = caps.host_ram_mb.saturating_sub(self.host_ram_reserve_mb);
        if self.guest_ram_mb_max > usable {
            return Err("guest RAM exceeds host reserve budget");
        }
        Ok(())
    }

    /// Guest sizing + QEMU shape under Ivy constraints: `-cpu host`
    /// (never `-cpu max` TCG), std VGA headless, no VFIO/hostdev/
    /// iommu_platform anywhere in machine or extra args.
    pub fn validate_qemu(
        &self,
        caps: &HostCpuCaps,
        qemu: &QemuConfig,
        fb: &GuestFramebufferPolicy,
    ) -> Result<(), &'static str> {
        self.validate(caps)?;
        qemu.validate()?;
        fb.validate()?;
        if qemu.cpu != "host" {
            return Err("Ivy Bridge guest must use -cpu host, not max/TCG model");
        }
        if qemu.cpus < self.guest_vcpus_min || qemu.cpus > self.guest_vcpus_max {
            return Err("guest vCPUs outside 2-4 Ivy Bridge budget");
        }
        let ram = qemu.memory_mb as u64;
        if ram < self.guest_ram_mb_min || ram > self.guest_ram_mb_max {
            return Err("guest RAM outside 4-6GB Ivy Bridge budget");
        }
        if qemu.vga != fb.qemu_vga {
            return Err("QEMU vga must match framebuffer policy (std)");
        }
        let mut all = vec![qemu.machine.as_str()];
        all.extend(qemu.extra_args.iter().map(|s| s.as_str()));
        for a in all {
            let low = a.to_ascii_lowercase();
            if low.contains("vfio")
                || low.contains("hostdev")
                || low.contains("iommu_platform")
                || low.contains("intel-iommu")
            {
                return Err("no VFIO/passthrough/IOMMU on Ivy Bridge host");
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestFramebufferPolicy {
    pub qemu_vga: String, // "std" — inbox UEFI GOP/basic display
    pub display: String,  // "none" — headless, no host window
    pub qmp_screendump_ok: bool,
    pub no_gpu_passthrough: bool,
}

impl GuestFramebufferPolicy {
    pub fn locked() -> Self {
        Self {
            qemu_vga: "std".into(),
            display: "none".into(),
            qmp_screendump_ok: true,
            no_gpu_passthrough: true,
        }
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.qemu_vga != "std" {
            return Err("guest VGA must be std (GOP/dwm/LogonUI, no passthrough)");
        }
        if self.display != "none" {
            return Err("guest display must be none (headless; game renders on host)");
        }
        if !self.no_gpu_passthrough {
            return Err("GPU passthrough forbidden (no VT-d)");
        }
        Ok(())
    }
}

/// This host: i7-3770K 4C/8T, 16GB, discrete GTX 1060 (Vulkan).
/// Guest budget 2-4 vCPU / 4-6GB; host keeps the rest for the game.
pub fn mikal_ivy_host_caps() -> HostCpuCaps {
    HostCpuCaps {
        vendor: "GenuineIntel".into(),
        model: "Ivy Bridge i7-3770K".into(),
        vmx: true,
        ept: true,
        unrestricted_guest: true,
        smep: true,
        smap: false,
        pcid: true, // INVPCID absent; policy allows either
        avx: true,
        avx2: false,
        iommu_vtd: false,
        host_cores: 4,
        host_threads: 8,
        host_ram_mb: 16384,
        host_discrete_gpu_vulkan: true,
        host_gpu_model: "GTX 1060".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn qemu(cpus: u32, mem: u32) -> QemuConfig {
        QemuConfig {
            binary: "qemu-system-x86_64".into(),
            machine: "q35,accel=kvm".into(),
            cpu: "host".into(),
            memory_mb: mem,
            cpus,
            ovmf_code: PathBuf::from("/usr/share/OVMF/OVMF_CODE.fd"),
            ovmf_vars: PathBuf::from("/var/lib/rustytree/OVMF_VARS.fd"),
            esp_disk: None,
            nic_model: "e1000e".into(),
            netdev_id: "n0".into(),
            serial_log: PathBuf::from("/var/log/rustytree/guest-serial.log"),
            qmp_socket: PathBuf::from("/run/rustytree/qemu.qmp"),
            vga: "std".into(),
            extra_args: vec![],
        }
    }

    #[test]
    fn locked_host_validates() {
        let p = IvyBridgePolicy::locked();
        let caps = mikal_ivy_host_caps();
        assert_eq!(caps.host_gpu_model, "GTX 1060");
        p.validate(&caps).unwrap();
        // Guest bounds inclusive: 2-4 vCPU, 4-6GB.
        for (c, m) in [(2, 4096), (4, 6144), (2, 6144), (4, 4096)] {
            p.validate_qemu(&caps, &qemu(c, m), &GuestFramebufferPolicy::locked())
                .unwrap();
        }
        let args = qemu(2, 4096).build_args().join(" ");
        assert!(args.contains("-vga std"), "{args}");
        assert!(args.contains("-display none"), "{args}");
        assert!(args.contains("-cpu host"), "{args}");
        assert!(!args.contains("vfio"), "{args}");
    }

    #[test]
    fn missing_caps_refused_missing_ivy_features_allowed() {
        let p = IvyBridgePolicy::locked();
        let mut caps = mikal_ivy_host_caps();
        // SMAP/AVX2/VT-d absent is the Ivy norm, not a refusal.
        assert!(!caps.smap && !caps.avx2 && !caps.iommu_vtd);
        p.validate(&caps).unwrap();
        caps.ept = false;
        assert!(p.validate(&caps).is_err());
        caps = mikal_ivy_host_caps();
        caps.host_discrete_gpu_vulkan = false; // HD 4000 only: no DXVK
        assert!(p.validate(&caps).is_err());
        caps = mikal_ivy_host_caps();
        caps.host_ram_mb = 8192;
        assert!(p.validate(&caps).is_err());
        let mut strict = p.clone();
        strict.forbid_vfio_passthrough = false;
        assert!(strict.validate(&mikal_ivy_host_caps()).is_err());
    }

    #[test]
    fn guest_budget_and_passthrough_refused() {
        let p = IvyBridgePolicy::locked();
        let caps = mikal_ivy_host_caps();
        let fb = GuestFramebufferPolicy::locked();
        assert!(p.validate_qemu(&caps, &qemu(1, 4096), &fb).is_err());
        assert!(p.validate_qemu(&caps, &qemu(8, 4096), &fb).is_err());
        assert!(p.validate_qemu(&caps, &qemu(2, 8192), &fb).is_err());
        let mut q = qemu(2, 4096);
        q.cpu = "max".into();
        assert!(p.validate_qemu(&caps, &q, &fb).is_err());
        q = qemu(2, 4096);
        q.extra_args = vec!["-device".into(), "vfio-pci,host=01:00.0".into()];
        assert!(p.validate_qemu(&caps, &q, &fb).is_err());
        q = qemu(2, 4096);
        q.machine = "q35,accel=kvm,kernel-irqchip=split".into();
        q.extra_args = vec!["intel-iommu,intremap=on".into()];
        assert!(p.validate_qemu(&caps, &q, &fb).is_err());
        let mut bad_fb = fb.clone();
        bad_fb.qemu_vga = "virtio".into();
        assert!(p.validate_qemu(&caps, &qemu(2, 4096), &bad_fb).is_err());
        bad_fb = fb;
        bad_fb.display = "gtk".into();
        assert!(bad_fb.validate().is_err());
    }
}
