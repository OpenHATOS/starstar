use std::path::PathBuf;

/// Parsed `starstar-slicer` CLI arguments (PrusaSlicer-compatible).
#[derive(Debug, Clone, PartialEq)]
pub struct CliArgs {
    pub datadir: Option<PathBuf>,
    pub printer_profile: Option<String>,
    pub print_profile: Option<String>,
    pub material_profile: Option<String>,
    pub load_inis: Vec<PathBuf>,
    pub save_ini: Option<PathBuf>,
    pub export_gcode: bool,
    pub output: Option<PathBuf>,
    pub binary_gcode: Option<bool>,
    pub dont_arrange: bool,
    pub center: Option<[f64; 2]>,
    pub threads: Option<usize>,
    pub generator: String,
    pub overrides: Vec<(String, String)>,
    pub models: Vec<PathBuf>,
}

impl Default for CliArgs {
    fn default() -> Self {
        Self {
            datadir: None,
            printer_profile: None,
            print_profile: None,
            material_profile: None,
            load_inis: Vec::new(),
            save_ini: None,
            export_gcode: false,
            output: None,
            binary_gcode: None,
            dont_arrange: false,
            center: None,
            threads: None,
            generator: "starstar".to_owned(),
            overrides: Vec::new(),
            models: Vec::new(),
        }
    }
}

/// Parses PrusaSlicer-compatible CLI arguments (excluding `argv[0]`).
///
/// Supports both `--flag value` and `--flag=value`, repeated `--load`,
/// and arbitrary `--<option> <value>` / `--<option>=<value>` overrides.
///
/// # Errors
///
/// Returns an error message when a required flag value is missing or malformed.
pub fn parse_args<I, S>(args: I) -> Result<CliArgs, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out = CliArgs::default();
    let mut iter = args.into_iter();

    while let Some(raw) = iter.next() {
        let arg = raw.as_ref();
        if arg == "-g" || arg == "--export-gcode" {
            out.export_gcode = true;
            continue;
        }
        if arg == "--dont-arrange" {
            out.dont_arrange = true;
            continue;
        }
        if arg == "-o" || arg == "--output" {
            let val = iter
                .next()
                .ok_or_else(|| format!("missing value for {arg}"))?;
            out.output = Some(PathBuf::from(val.as_ref()));
            continue;
        }

        if let Some(stripped) = arg.strip_prefix("--") {
            let (key, inline_val) = match stripped.split_once('=') {
                Some((k, v)) => (k, Some(v.to_owned())),
                None => (stripped, None),
            };

            let next_val = |iter: &mut <I as IntoIterator>::IntoIter| -> Result<String, String> {
                if let Some(v) = inline_val.clone() {
                    Ok(v)
                } else {
                    iter.next()
                        .map(|s| s.as_ref().to_owned())
                        .ok_or_else(|| format!("missing value for --{key}"))
                }
            };

            match key {
                "datadir" => out.datadir = Some(PathBuf::from(next_val(&mut iter)?)),
                "printer-profile" => out.printer_profile = Some(next_val(&mut iter)?),
                "print-profile" => out.print_profile = Some(next_val(&mut iter)?),
                "material-profile" => out.material_profile = Some(next_val(&mut iter)?),
                "load" => out.load_inis.push(PathBuf::from(next_val(&mut iter)?)),
                "save" => out.save_ini = Some(PathBuf::from(next_val(&mut iter)?)),
                "output" => out.output = Some(PathBuf::from(next_val(&mut iter)?)),
                "binary-gcode" => {
                    let v = next_val(&mut iter)?;
                    out.binary_gcode = Some(matches!(v.as_str(), "1" | "true" | "yes"));
                }
                "center" => {
                    let v = next_val(&mut iter)?;
                    let (xs, ys) = v
                        .split_once(',')
                        .ok_or_else(|| format!("invalid --center value: {v}"))?;
                    let x = xs
                        .trim()
                        .parse::<f64>()
                        .map_err(|e| format!("invalid --center x: {e}"))?;
                    let y = ys
                        .trim()
                        .parse::<f64>()
                        .map_err(|e| format!("invalid --center y: {e}"))?;
                    out.center = Some([x, y]);
                }
                "threads" => {
                    let v = next_val(&mut iter)?;
                    let n = v
                        .parse::<usize>()
                        .map_err(|e| format!("invalid --threads value: {e}"))?;
                    out.threads = Some(n);
                }
                "generator" => out.generator = next_val(&mut iter)?,
                _ => {
                    let v = next_val(&mut iter)?;
                    out.overrides.push((key.replace('-', "_"), v));
                }
            }
        } else {
            out.models.push(PathBuf::from(arg));
        }
    }

    Ok(out)
}
