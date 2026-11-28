use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::fs;
use std::io::Write;
use std::path::Path;

fn main() {
    let files: &[(&str, &str)] = &[
        ("../../target/release/MickyView.dll", "MickyView.dll"),
        ("../../assets/pdfium.dll", "pdfium.dll"),
        ("../../app/manager/src-tauri/target/release/MickyViewManager.exe", "MickyViewManager.exe"),
        ("../../target/release/MickyViewTest.exe", "MickyViewTest.exe"),
        ("../../README.md", "README.md"),
    ];

    let mut archive = Vec::new();
    archive.extend_from_slice(&(files.len() as u32).to_le_bytes());

    for (src_rel, dst_rel) in files {
        let full = Path::new(src_rel);
        println!("cargo:rerun-if-changed={}", full.display());
        let data = fs::read(full).unwrap_or_else(|e| {
            panic!("Missing build artifact {} (run build-release.ps1 first): {e}", full.display())
        });
        let name_bytes = dst_rel.as_bytes();
        archive.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
        archive.extend_from_slice(name_bytes);
        archive.extend_from_slice(&(data.len() as u64).to_le_bytes());
        archive.extend_from_slice(&data);
    }

    let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
    enc.write_all(&archive).expect("zlib write");
    let compressed = enc.finish().expect("zlib finish");

    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR");
    fs::write(Path::new(&out_dir).join("payload.zlib"), compressed).expect("write payload");

    let manifest = r#"
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="requireAdministrator" uiAccess="false" />
      </requestedPrivileges>
    </security>
  </trustInfo>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*" />
    </dependentAssembly>
  </dependency>
</assembly>
"#;

    let attrs = tauri_build::Attributes::new()
        .windows_attributes(tauri_build::WindowsAttributes::new().app_manifest(manifest));
    tauri_build::try_build(attrs).expect("failed to run tauri-build");
}
