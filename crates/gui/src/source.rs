use eframe::egui;
use std::{
    collections::HashMap,
    fmt::Write as _,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
    thread,
};

pub(crate) struct Source {
    path: String,
    loaded: Option<PathBuf>,
    saved: String,
    code: String,
    variables: HashMap<String, String>,
    offset: [f64; 3],
    rotation: f64,
    status: String,
    build: Option<mpsc::Receiver<String>>,
}

impl Source {
    pub(crate) fn new(model: &Path) -> Self {
        Self {
            path: model.with_extension("py").display().to_string(),
            loaded: None,
            saved: String::new(),
            code: String::new(),
            variables: HashMap::new(),
            offset: [0.; 3],
            rotation: 0.,
            status: String::new(),
            build: None,
        }
    }

    fn save(&mut self) -> io::Result<()> {
        let path = self
            .loaded
            .as_ref()
            .ok_or_else(|| io::Error::other("Open a source file first."))?;
        if fs::read_to_string(path)? != self.saved {
            return Err(io::Error::other(
                "Source changed on disk. Reload before saving.",
            ));
        }
        if self.code != self.saved {
            let mut file =
                tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
            file.as_file()
                .set_permissions(fs::metadata(path)?.permissions())?;
            file.write_all(self.code.as_bytes())?;
            file.persist(path)?;
            self.saved.clone_from(&self.code);
        }
        Ok(())
    }

    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, object: Option<&str>) {
        if let Some(rx) = &self.build {
            match rx.try_recv() {
                Ok(message) => {
                    self.status = message;
                    self.build = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(_) => {
                    self.status = "Build worker stopped".into();
                    self.build = None;
                }
            }
        }
        ui.label("Python source path");
        ui.text_edit_singleline(&mut self.path);
        if ui
            .add_enabled(
                self.build.is_none(),
                egui::Button::new(if self.saved == self.code {
                    "Open / reload source"
                } else {
                    "Discard edits and reload"
                }),
            )
            .clicked()
        {
            match fs::canonicalize(&self.path)
                .and_then(|path| Ok((fs::read_to_string(&path)?, path)))
            {
                Ok((code, path)) => {
                    self.saved.clone_from(&code);
                    self.code = code;
                    self.loaded = Some(path);
                    self.variables.clear();
                    self.status.clear();
                }
                Err(e) => self.status = e.to_string(),
            }
        }
        if let Some(path) = self.loaded.clone() {
            ui.label(path.display().to_string());
            if let Some(object) = object {
                ui.collapsing(format!("Transform {object}"), |ui| {
                    ui.label("CadQuery variable for this object");
                    let variable = self.variables.entry(object.to_owned()).or_insert_with(|| {
                        let name = object.split(" · ").next().unwrap_or(object);
                        if self.code.lines().any(|line| line.starts_with(&format!("{name} ="))) { name.to_owned() } else { String::new() }
                    });
                    ui.text_edit_singleline(variable);
                    ui.label("Translation X / Y / Z (mm)");
                    ui.horizontal(|ui| for value in &mut self.offset { ui.add(egui::DragValue::new(value).speed(0.1)); });
                    ui.add(egui::DragValue::new(&mut self.rotation).prefix("Z rotation ").suffix("°"));
                    ui.label("Place # starstar-edit on its own line after defining the variable and before export.");
                    if ui.button("Insert transform in Python").clicked() {
                        match insert_transform(&self.code, variable.trim(), self.offset, self.rotation) {
                            Ok(code) => { self.code = code; self.status = "Transform inserted. Save and rebuild to apply.".into(); }
                            Err(e) => self.status = e.into(),
                        }
                    }
                });
            }
            egui::ScrollArea::both()
                .id_salt("python code")
                .max_height(240.)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.code)
                            .code_editor()
                            .desired_width(480.),
                    );
                });
            if ui
                .add_enabled(self.build.is_none(), egui::Button::new("Save and rebuild"))
                .clicked()
            {
                if let Err(e) = self.save() {
                    self.status = e.to_string();
                } else {
                    let (tx, rx) = mpsc::channel();
                    self.build = Some(rx);
                    self.status = "Running Python…".into();
                    let ctx = ui.ctx().clone();
                    thread::spawn(move || {
                        let result = run_script(&path);
                        let _ = tx.send(result.unwrap_or_else(|e| e.to_string()));
                        ctx.request_repaint();
                    });
                }
            }
        }
        ui.label(&self.status);
    }
}

fn run_script(path: &Path) -> io::Result<String> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing script directory"))?;
    let output = match Command::new("uv")
        .args(["run", "--script"])
        .arg(path)
        .current_dir(dir)
        .output()
    {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Command::new("python3")
            .arg(path)
            .current_dir(dir)
            .output()?,
        other => other?,
    };
    Ok(format!(
        "Python {}\n{}{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    ))
}

fn insert_transform(
    code: &str,
    var: &str,
    [x, y, z]: [f64; 3],
    angle: f64,
) -> Result<String, &'static str> {
    if var.is_empty()
        || var.starts_with(|c: char| c.is_ascii_digit())
        || !var.chars().all(|c| c == '_' || c.is_ascii_alphanumeric())
    {
        return Err("Enter a Python variable name.");
    }
    let mut markers = code.lines().filter(|line| line.trim() == "# starstar-edit");
    let line = markers
        .next()
        .ok_or("Add the # starstar-edit line before export.")?;
    if markers.next().is_some() {
        return Err("Use one # starstar-edit line.");
    }
    let indent = &line[..line.len() - line.trim_start().len()];
    let mut result = String::new();
    for original in code.split_inclusive('\n') {
        if original.trim() == "# starstar-edit" {
            let _ = writeln!(
                result,
                "{indent}{var} = {var}.rotate((0, 0, 0), (0, 0, 1), {angle}).translate(({x}, {y}, {z}))"
            );
        }
        result.push_str(original);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserts_transform_before_export_in_same_scope() {
        let code = "def build():\n    post = shape()\n    # starstar-edit\n    return post";
        let edited = insert_transform(code, "post", [5., -1., 2.], 90.).unwrap();
        assert!(edited.contains("    post = post.rotate((0, 0, 0), (0, 0, 1), 90).translate((5, -1, 2))\n    # starstar-edit"));
        assert!(edited.ends_with("    return post"));
        assert!(insert_transform(code, "post()", [0.; 3], 0.).is_err());
        assert!(insert_transform("print(1)", "part", [0.; 3], 0.).is_err());
    }

    #[test]
    fn keeps_external_source_edits() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("source.py");
        fs::write(&path, "external")?;
        let mut source = Source::new(&path);
        source.loaded = Some(path.clone());
        source.saved = "old".into();
        source.code = "new".into();
        assert!(source.save().is_err());
        assert_eq!(fs::read_to_string(path)?, "external");
        Ok(())
    }
}
