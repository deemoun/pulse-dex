// SPDX-License-Identifier: GPL-3.0-only
use pulse_dex::{
    AndroidManifest, AndroidResources, ApkFile, ApkSigner, BuildMode, BuildOptions, DexFile,
    decode_with_progress, verify_apk,
};
use std::{
    env, fs,
    io::{BufWriter, Write},
    path::Path,
};

const USAGE: &str = "pulse-dex commands:
  -V, --version
  check FILE.smali
  nav INPUT def|uses|parents|children|callers|callees|complete SYMBOL [CACHE_DIR]
  diff OLD NEW
  search INPUT class|method|string|line QUERY
  decode INPUT DIR
  build DIR FILE.dex [--mode fast|balanced|low-memory]
  index INPUT LIST
  show:N INPUT FILE.smali
  java:N INPUT FILE.java
  java INPUT NEW_DIR
  repack INPUT.apk DIR OUTPUT.apk KEY.pem|--debug [--mode fast|balanced|low-memory]
  sign INPUT.apk OUTPUT.apk KEY.pem|--debug
  resources INPUT.apk
  strings INPUT.apk [NAME]
  set-string INPUT.apk OUTPUT.apk KEY.pem|--debug NAME CONFIG TEXT [NAME CONFIG TEXT ...]
  manifest INPUT.apk
  set-version INPUT.apk OUTPUT.apk CODE NAME KEY.pem|--debug
  verify INPUT.apk
INPUT accepts .dex or .apk. --debug creates a new temporary key on each invocation.";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<_> = env::args_os().collect();
    if matches!(&args[1..], [flag] if flag == "-V" || flag == "--version") {
        println!("pulse-dex {}", pulse_dex::VERSION);
        return Ok(());
    }
    let mut mode = BuildMode::default();
    let expected = match args.get(1).and_then(|s| s.to_str()) {
        Some("build") => 6,
        Some("repack") => 8,
        _ => 0,
    };
    if args.len() == expected && expected > 0 {
        let idx = if args[2] == "--mode" { 2 } else { expected - 2 };
        if args[idx] != "--mode" {
            return Err(USAGE.into());
        }
        mode = args[idx + 1].to_str().ok_or(USAGE)?.parse()?;
        args.drain(idx..idx + 2);
    }
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(8);
    rayon::ThreadPoolBuilder::new()
        .num_threads(workers)
        .build_global()?;
    let command = args.get(1).and_then(|s| s.to_str());
    let signer = |key: &std::ffi::OsStr| {
        if key == "--debug" {
            ApkSigner::ephemeral()
        } else {
            ApkSigner::from_pem(key)
        }
    };
    match (command, &args[1..]) {
        (Some("check"), [_, input]) => {
            let issues = pulse_dex::diagnose(&fs::read_to_string(input)?);
            for d in &issues {
                eprintln!(
                    "{}:{}:{} {}",
                    Path::new(input).display(),
                    d.line,
                    d.column,
                    d.message
                );
            }
            if !issues.is_empty() {
                return Err("Smali diagnostics failed".into());
            }
            return Ok(());
        }
        (Some("nav"), [_, path, action, key, cache @ ..]) if cache.len() <= 1 => {
            let key = key.to_str().ok_or("Expected a UTF-8 symbol")?;
            let action = action.to_str().ok_or(USAGE)?;
            let mut job = pulse_dex::Job::default();
            let nav = if let Some(dir) = cache.first() {
                job.navigation_cached(path, dir)?.0
            } else {
                job.navigation(path)?
            };
            let mut out = BufWriter::new(std::io::stdout().lock());
            let mut show = |loc: pulse_dex::Location<'_>| {
                writeln!(
                    out,
                    "{}\t{}\t{}\t{}\t{}",
                    loc.dex,
                    loc.index,
                    loc.line,
                    loc.class,
                    loc.method.unwrap_or("-")
                )
            };
            match action {
                "def" => show(nav.definition(key).ok_or("Definition not found")?)?,
                "uses" => {
                    for loc in nav.usages(key) {
                        show(loc)?;
                    }
                }
                "parents" => {
                    for name in nav.parents(key) {
                        writeln!(out, "{name}")?;
                    }
                }
                "children" => {
                    for name in nav.descendants(key) {
                        writeln!(out, "{name}")?;
                    }
                }
                "callers" => {
                    for name in nav.callers(key) {
                        writeln!(out, "{name}")?;
                    }
                }
                "callees" => {
                    for name in nav.callees(key) {
                        writeln!(out, "{name}")?;
                    }
                }
                "complete" => {
                    for name in nav.complete(key) {
                        writeln!(out, "{name}")?;
                    }
                }
                _ => return Err(USAGE.into()),
            }
            out.flush()?;
            return Ok(());
        }
        (Some("diff"), [_, old, new]) => {
            let mut out = BufWriter::new(std::io::stdout().lock());
            let location = |value: Option<(String, usize)>| {
                value.map_or_else(|| "-".to_owned(), |(dex, index)| format!("{dex}#{index}"))
            };
            for row in pulse_dex::Job::default().diff(old, new)? {
                writeln!(
                    out,
                    "{:?}\t{}\t{}\t{}",
                    row.change,
                    row.class,
                    location(row.before),
                    location(row.after)
                )?;
                for (name, change) in row.methods {
                    writeln!(out, "  {change:?}\t{name}")?;
                }
            }
            out.flush()?;
            return Ok(());
        }
        (Some("search"), [_, path, scope, query]) => {
            use pulse_dex::Scope;
            let scope = match scope.to_str() {
                Some("class") => Scope::Class,
                Some("method") => Scope::Method,
                Some("string") => Scope::String,
                Some("line") => Scope::Line,
                _ => return Err(USAGE.into()),
            };
            let mut out = BufWriter::new(std::io::stdout().lock());
            pulse_dex::Job::default().search(
                path,
                scope,
                query.to_str().ok_or("Expected UTF-8 query")?,
                |hit| {
                    writeln!(
                        out,
                        "{}\t{}\t{}\t{}\t{}\t{}",
                        hit.dex,
                        hit.index,
                        hit.class,
                        hit.method.as_deref().unwrap_or("-"),
                        hit.line,
                        hit.text
                    )?;
                    Ok(())
                },
            )?;
            out.flush()?;
            return Ok(());
        }
        (Some("repack"), [_, input, dir, output, key]) => {
            signer(key)?.rebuild_with_mode(input, dir, output, mode)?;
            return Ok(());
        }
        (Some("sign"), [_, input, output, key]) => {
            signer(key)?.sign(input, output)?;
            return Ok(());
        }
        (Some("resources"), [_, input]) => {
            let resources = AndroidResources::open(input)?;
            let mut out = BufWriter::new(std::io::stdout().lock());
            for resource in resources.table()?.resources() {
                for (config, value) in resource.values() {
                    let qualifier = if config.is_default() {
                        "default".into()
                    } else {
                        config.to_string()
                    };
                    writeln!(
                        out,
                        "{:#010x}\t{}\t{}\t{:?}",
                        resource.id().0,
                        resource,
                        qualifier,
                        value.to_string()
                    )?;
                }
            }
            out.flush()?;
            return Ok(());
        }
        (Some("strings"), [_, input, rest @ ..]) if rest.len() <= 1 => {
            let name = rest
                .first()
                .map(|n| n.to_str().ok_or("Expected UTF-8 resource key"))
                .transpose()?;
            let mut out = BufWriter::new(std::io::stdout().lock());
            for row in AndroidResources::open(input)?.strings(name)? {
                writeln!(
                    out,
                    "{:#010x}\t{}\t{}\t{:?}",
                    row.id, row.name, row.config, row.text
                )?;
            }
            out.flush()?;
            return Ok(());
        }
        (Some("set-string"), [_, input, output, key, edits @ ..])
            if !edits.is_empty() && edits.len() % 3 == 0 =>
        {
            signer(key)?.edit_resources(input, output, |resources| {
                for group in edits.as_chunks::<3>().0 {
                    let utf8 = |i: usize| {
                        group[i].to_str().ok_or(pulse_dex::Error::InvalidInput(
                            "Expected UTF-8 string arguments",
                        ))
                    };
                    resources.set_string(utf8(0)?, utf8(1)?, utf8(2)?)?;
                }
                Ok(())
            })?;
            return Ok(());
        }
        (Some("manifest"), [_, input]) => {
            println!("{}", AndroidManifest::open(input)?.to_xml());
            return Ok(());
        }
        (Some("set-version"), [_, input, output, code, name, key]) => {
            let code = code
                .to_str()
                .ok_or("Expected numeric versionCode")?
                .parse()?;
            let name = name.to_str().ok_or("Expected UTF-8 versionName")?;
            signer(key)?.edit_manifest(input, output, |m| m.set_version(code, name))?;
            return Ok(());
        }
        (Some("verify"), [_, input]) => {
            let hash = verify_apk(input)?;
            let fingerprint = hash.iter().map(|b| format!("{b:02x}")).collect::<String>();
            println!("Signer SHA-256: {fingerprint}");
            return Ok(());
        }
        (Some("-h" | "--help"), [_]) => {
            println!("{USAGE}");
            return Ok(());
        }
        (Some("index" | "decode" | "build" | "java"), [_, _, _]) => {}
        (Some(action), [_, _, _]) if action.starts_with("show:") || action.starts_with("java:") => {
        }
        _ => return Err(USAGE.into()),
    }
    let profile = env::var_os("PULSE_DEX_PROFILE").is_some();
    let mut last = std::time::Instant::now();
    let mut totals = Vec::<(&'static str, std::time::Duration)>::new();
    let report = |phase: &'static str| {
        if profile {
            let elapsed = last.elapsed();
            if let Some((_, total)) = totals.iter_mut().find(|(name, _)| *name == phase) {
                *total += elapsed;
            } else {
                totals.push((phase, elapsed));
            }
        }
        last = std::time::Instant::now();
    };
    let src = Path::new(&args[2]);
    let dest = Path::new(&args[3]);
    let apk = src
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("apk"));
    match args[1].to_str() {
        Some("java") => {
            fs::create_dir(dest)?;
            let (mut classes, mut mixed, mut retained) = (0, 0, 0);
            // Overlap ordered disk writes with the next parallel render batch.
            std::thread::scope(|scope| -> Result<(), Box<dyn std::error::Error>> {
                let (tx, rx) = std::sync::mpsc::sync_channel::<(usize, String)>(64);
                let writer = scope.spawn(move || -> std::io::Result<()> {
                    for (index, text) in rx {
                        let path = dest.join(format!("{index:06}.java"));
                        fs::File::create_new(path)?.write_all(text.as_bytes())?;
                    }
                    Ok(())
                });
                let result = pulse_dex::Job::default().java_views(src, |_, index, _, view| {
                    tx.send((index, view.text))
                        .map_err(|_| std::io::Error::from(std::io::ErrorKind::BrokenPipe))?;
                    classes += 1;
                    mixed += usize::from(!view.unsupported.is_empty());
                    retained += view.unsupported.len();
                    Ok(())
                });
                drop(tx);
                writer
                    .join()
                    .map_err(|_| std::io::Error::other("Java writer panicked"))??;
                result?;
                Ok(())
            })?;
            eprintln!("{classes} classes, {retained} retained Smali lines in {mixed} classes");
        }
        Some("decode") if apk => ApkFile::decode(src, dest)?,
        Some("index") => {
            let names = if apk {
                ApkFile::index(src)?
            } else {
                DexFile::index(&fs::read(src)?)?
            };
            let mut out = BufWriter::new(fs::File::create_new(dest)?);
            for name in names {
                writeln!(out, "{name}")?;
            }
            out.flush()?;
        }
        Some(action) if action.starts_with("java:") || action.starts_with("show:") => {
            let index = action[5..].parse()?;
            let source = if action.starts_with("java:") {
                let view = if apk {
                    pulse_dex::ApkBrowser::open(src)?.java_at(index)?
                } else {
                    DexFile::open(src)?.java_at(index)?
                };
                if !view.unsupported.is_empty() {
                    eprintln!(
                        "{} Smali lines retained as comments",
                        view.unsupported.len()
                    );
                }
                view.text
            } else if apk {
                ApkFile::smali_at_path(src, index)?
            } else {
                DexFile::open(src)?.smali_at(index)?
            };
            fs::File::create_new(dest)?.write_all(source.as_bytes())?;
        }
        Some("decode") => decode_with_progress(src, dest, report)?,
        Some("build") => BuildOptions {
            strict: env::var_os("PULSE_DEX_STRICT").is_some(),
            ..Default::default()
        }
        .build_with_mode_and_progress(src, dest, mode, report)?,
        _ => return Err("Unknown action".into()),
    }
    for (phase, total) in totals {
        eprintln!("{phase} {:.2} ms", total.as_secs_f64() * 1000.0);
    }
    Ok(())
}
