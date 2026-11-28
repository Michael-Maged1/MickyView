use mickyview_core::image_ops::encode_bgra_as_png;
use mickyview_core::render_file;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn print_usage() {
    eprintln!("Usage: MickyViewTest.exe <input.psd|input.pdf> <max_size> [output.png]");
    eprintln!("  Renders a thumbnail using mickyview-core and saves it as a PNG.");
    eprintln!("  Looks for pdfium.dll next to MickyViewTest.exe (or in assets/ during dev).");
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 || args.len() > 4 {
        print_usage();
        return ExitCode::from(2);
    }

    let input_path = PathBuf::from(&args[1]);
    let max_size: u32 = match args[2].parse() {
        Ok(v) if v > 0 => v,
        _ => {
            eprintln!("Error: <max_size> must be a positive integer.");
            return ExitCode::from(2);
        }
    };

    let output_path = if args.len() == 4 {
        PathBuf::from(&args[3])
    } else {
        let stem = input_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("thumbnail");
        input_path.with_file_name(format!("{stem}_thumb_{max_size}.png"))
    };

    // Prefer pdfium.dll next to the executable (default `None`), with a dev fallback to repo `assets/`.
    let exe_has_pdfium = mickyview_core::pdf_render::resolve_module_dir()
        .map(|d| d.join(mickyview_core::constants::PDFIUM_FILE_NAME).is_file())
        .unwrap_or(false);

    let fallback_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("assets");

    let pdfium_dir = if exe_has_pdfium {
        None
    } else if fallback_dir
        .join(mickyview_core::constants::PDFIUM_FILE_NAME)
        .is_file()
    {
        Some(fallback_dir.as_path())
    } else {
        None
    };

    match render_file(&input_path, max_size, pdfium_dir) {
        Ok(bgra) => match encode_bgra_as_png(&bgra) {
            Ok(png_bytes) => match std::fs::write(&output_path, &png_bytes) {
                Ok(()) => {
                    println!(
                        "OK: {} -> {} ({}x{}, {} bytes)",
                        input_path.display(),
                        output_path.display(),
                        bgra.width,
                        bgra.height,
                        png_bytes.len()
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Error writing {}: {e}", output_path.display());
                    ExitCode::FAILURE
                }
            },
            Err(e) => {
                eprintln!("Error encoding PNG: {e}");
                ExitCode::FAILURE
            }
        },
        Err(e) => {
            eprintln!("Error rendering {}: {e}", input_path.display());
            ExitCode::FAILURE
        }
    }
}
