use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Describes the portable OCI container bundle stored on your USB drive.
#[derive(Debug, Clone)]
pub struct UsbOciBundle {
    pub usb_mount_root: PathBuf,
    pub bundle_dir: PathBuf,
    pub rootfs_dir: PathBuf,
    pub config_json_path: PathBuf,
}

impl UsbOciBundle {
    /// Prepares `/mnt/usb/nk-bundle/rootfs` with Windows `C:\Windows\System32`
    /// and writes an OCI `config.json` compatible with `kiri-image` and `kiri`.
    pub fn prepare_on_usb(usb_mount: impl AsRef<Path>, target_exe: &str) -> io::Result<Self> {
        let usb_mount_root = usb_mount.as_ref().to_path_buf();
        let bundle_dir = usb_mount_root.join("nk-bundle");
        let rootfs_dir = bundle_dir.join("rootfs");
        let win_sys32 = rootfs_dir.join("Windows").join("System32");
        let bin_dir = rootfs_dir.join("bin");

        fs::create_dir_all(&win_sys32)?;
        fs::create_dir_all(&bin_dir)?;

        // Register bundle metadata with `kiri_image` layout conventions
        let _image_manifest_dir = bundle_dir.join("blobs").join("sha256");
        fs::create_dir_all(&_image_manifest_dir)?;

        let config_json_path = bundle_dir.join("config.json");
        let oci_spec = format!(
            r#"{{
  "ociVersion": "1.0.2",
  "process": {{
    "terminal": true,
    "user": {{ "uid": 0, "gid": 0 }},
    "args": ["/bin/nk-host", "{}"],
    "env": [
      "PATH=/bin:/Windows/System32",
      "SystemRoot=C:\\Windows",
      "NK_USB_ROOT=/Windows"
    ],
    "cwd": "/Windows/System32"
  }},
  "root": {{
    "path": "rootfs",
    "readonly": false
  }},
  "linux": {{
    "namespaces": [
      {{ "type": "pid" }},
      {{ "type": "mount" }},
      {{ "type": "ipc" }},
      {{ "type": "uts" }}
    ]
  }}
}}"#,
            target_exe
        );
        fs::write(&config_json_path, oci_spec)?;

        Ok(Self {
            usb_mount_root,
            bundle_dir,
            rootfs_dir,
            config_json_path,
        })
    }

    /// Resolves a Windows NT path (`\??\C:\Windows\System32\cmd.exe`) to the USB rootfs path.
    pub fn resolve_nt_path(&self, nt_path: &str) -> PathBuf {
        let stripped = nt_path
            .trim_start_matches("\\??\\")
            .trim_start_matches("C:\\")
            .trim_start_matches("c:\\")
            .replace('\\', "/");
        self.rootfs_dir.join(stripped)
    }
}
