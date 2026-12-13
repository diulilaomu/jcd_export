#![forbid(unsafe_code)]

use jcd_export::{export, model::parse_document, probe_file};
use std::error::Error;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::Path;
use std::process::ExitCode;

const LIMIT: u64 = 64 * 1024 * 1024;
const USAGE: &str = "jcd-export probe INPUT.jcd
jcd-export inspect INPUT.jcd
jcd-export points INPUT.jcd OUTPUT.csv
jcd-export obj INPUT.jcd OUTPUT.obj
jcd-export stl INPUT.jcd OUTPUT.stl
jcd-export jpg INPUT.jcd OUTPUT.jpg [--size WxH] [--views 1|2|4] [--quality 1..100] [--wireframe]

JPEG previews require the jpeg feature (enabled by default). Defaults: 1024x1024,
one isometric view, quality 95. Use 128 to 4096 pixels per dimension.
Extracts stored data, including hidden objects. OBJ and STL include only type 4
meshes. STL requires triangles. Output files must not already exist.";

#[cfg(feature = "jpeg")]
fn preview_options(args: &[std::ffi::OsString]) -> Result<export::PreviewOptions, Box<dyn Error>> {
    let mut options = export::PreviewOptions::default();
    let mut args = args
        .iter()
        .map(|v| v.to_str().ok_or("invalid JPG argument"));
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or("missing JPG option value")?;
        match flag? {
            "--size" => {
                let (w, h) = value()?.split_once('x').ok_or("expected --size WxH")?;
                options.width = w.parse()?;
                options.height = h.parse()?;
            }
            "--views" => options.views = value()?.parse()?,
            "--quality" => options.quality = value()?.parse()?,
            "--wireframe" => options.wireframe = true,
            other => return Err(format!("unknown JPG option: {other}").into()),
        }
    }
    Ok(options)
}

fn write_new(
    path: &Path,
    emit: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> io::Result<()> {
    let mut out = BufWriter::new(File::create_new(path)?);
    if let Err(error) = emit(&mut out).and_then(|()| out.flush()) {
        drop(out);
        if let Err(cleanup) = fs::remove_file(path) {
            eprintln!("Could not remove incomplete output: {cleanup}");
        }
        return Err(error);
    }
    Ok(())
}

fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let command = args.first().and_then(|s| s.to_str()).unwrap_or("");
    match (command, args.len()) {
        ("-h" | "--help", 1) => {
            println!("{USAGE}");
            return Ok(());
        }
        ("probe", 2) => {
            let info = probe_file(&args[1])?;
            println!("{:?}, {} bytes (prefix only)", info.kind, info.byte_len);
            return Ok(());
        }
        #[cfg(not(feature = "jpeg"))]
        ("jpg" | "jpeg", _) => return Err("rebuild with --features jpeg to enable JPG".into()),
        #[cfg(feature = "jpeg")]
        ("jpg" | "jpeg", 3..) => {}
        ("inspect", 2) | ("points" | "obj" | "stl", 3) => {}
        _ => return Err(USAGE.into()),
    }

    let mut data = Vec::new();
    File::open(&args[1])?
        .take(LIMIT + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err("CLI input limit exceeded (64 MiB)".into());
    }
    let doc = parse_document(&data)?;
    drop(data);
    #[cfg(feature = "jpeg")]
    if matches!(command, "jpg" | "jpeg") {
        let options = preview_options(&args[3..])?;
        eprintln!(
            "Stored geometry, including hidden objects and Boolean inputs. Surfaces show control nets."
        );
        return Ok(write_new(Path::new(&args[2]), |out| {
            let report = export::write_jpg(&doc, out, &options)?;
            eprintln!(
                "{} segments, {} triangles, {} outline fallbacks, {} unresolved references",
                report.segments,
                report.triangles,
                report.outline_fallbacks,
                report.unresolved_references
            );
            Ok(())
        })?);
    }
    if command == "inspect" {
        let mut out = BufWriter::new(io::stdout().lock());
        export::write_inventory(&doc, &mut out)?;
        out.flush()?;
    } else {
        if command == "points" {
            eprintln!(
                "Stored points only, including hidden objects. No curve or surface evaluation."
            );
        } else {
            eprintln!(
                "Stored type 4 meshes only, including hidden objects. No Boolean evaluation or reference expansion."
            );
        }
        write_new(Path::new(&args[2]), |out| match command {
            "points" => export::write_points(&doc, out),
            "obj" => export::write_obj(&doc, out),
            "stl" => export::write_stl(&doc, out),
            _ => unreachable!(),
        })?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("jcd-export: {error}");
            ExitCode::FAILURE
        }
    }
}
