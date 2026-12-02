mod mesh;
mod source;
mod step_repair;
mod viewport;
mod watch;

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, mpsc},
};

use eframe::{egui, egui_wgpu};
use thiserror::Error;

use crate::{
    mesh::Format,
    viewport::{Camera, DEPTH_BITS, ModelGpu},
    watch::ModelWatcher,
};

const APP_ID: &str = "io.github.hatchertechnology.starstar";

/// A file or desktop error encountered while opening a model preview.
#[derive(Debug, Error)]
pub enum PreviewError {
    #[error("Could not open {}: {message}", path.display())]
    Model { path: PathBuf, message: String },
    #[error("Could not start the desktop preview: {0}")]
    Window(#[from] eframe::Error),
}

fn model_error(path: &Path, message: impl Into<String>) -> PreviewError {
    PreviewError::Model {
        path: path.to_owned(),
        message: message.into(),
    }
}

/// Opens a window for the given STL or STEP model and runs until it closes.
/// Changes to the file refresh the model in place. Call this on the main thread.
///
/// # Errors
///
/// Returns an error if the window cannot be opened or the model was never loaded.
pub fn preview(path: &Path) -> Result<(), PreviewError> {
    let format = Format::from_path(path).map_err(|err| model_error(path, err.to_string()))?;
    drop(watch::open_model(path).map_err(|err| model_error(path, err.to_string()))?);
    let model_path = path.to_owned();
    let filename = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("assets/starstar.png"))
        .map_err(|err| eframe::Error::AppCreation(Box::new(err)))?;
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        depth_buffer: DEPTH_BITS,
        viewport: egui::ViewportBuilder::default()
            .with_app_id(APP_ID)
            .with_icon(icon)
            .with_inner_size([960., 680.])
            .with_min_inner_size([420., 300.]),
        ..Default::default()
    };
    let error = Rc::new(RefCell::new(None));
    let app_error = Rc::clone(&error);
    let title = format!("Starstar Preview — {filename}");
    eframe::run_native(
        &title,
        options,
        Box::new(move |cc| {
            let render_state = cc
                .wgpu_render_state
                .clone()
                .ok_or("Graphics device unavailable.")?;
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            let ctx = cc.egui_ctx.clone();
            let source = source::Source::new(&model_path);
            let watcher = ModelWatcher::start(model_path, format, move || ctx.request_repaint())?;
            Ok(Box::new(Preview {
                filename: filename.into_owned(),
                model: Model::Loading,
                source,
                objects: Vec::new(),
                vertices: Vec::new(),
                selected: 0,
                watcher: Some(watcher),
                reload_error: None,
                skipped_faces: Vec::new(),
                camera: Camera::default(),
                render_state,
                error: app_error,
            }))
        }),
    )?;
    let message = error.take();
    message.map_or(Ok(()), |message| Err(model_error(path, message)))
}

enum Model {
    Loading,
    Ready(Arc<ModelGpu>),
    Failed,
}

struct Object {
    name: String,
    range: std::ops::Range<usize>,
    visible: bool,
    opacity: f32,
    wire: bool,
    color: Option<[f32; 3]>,
}

impl Object {
    fn upload(&self, vertices: &[mesh::Vertex], gpu: &ModelGpu, queue: &egui_wgpu::wgpu::Queue) {
        let mut data = vertices[self.range.clone()].to_vec();
        for v in &mut data {
            v.style = [
                if self.visible { self.opacity } else { 0. },
                f32::from(self.wire),
            ];
            if let Some(color) = self.color {
                v.color = color;
            }
        }
        gpu.update(queue, self.range.start, &data);
    }
}

struct Preview {
    source: source::Source,
    objects: Vec<Object>,
    selected: usize,
    vertices: Vec<mesh::Vertex>,
    filename: String,
    model: Model,
    watcher: Option<ModelWatcher>,
    reload_error: Option<String>,
    skipped_faces: Vec<String>,
    camera: Camera,
    render_state: egui_wgpu::RenderState,
    error: Rc<RefCell<Option<String>>>,
}

impl Preview {
    fn inspector(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("inspector")
            .default_size(280.)
            .resizable(true)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading("Objects");
                    if let Model::Ready(gpu) = &self.model {
                        for (index, obj) in self.objects.iter_mut().enumerate() {
                            let mut changed = false;
                            ui.horizontal(|ui| {
                                changed |= ui
                                    .checkbox(&mut obj.visible, "")
                                    .on_hover_text("Visible")
                                    .changed();
                                if ui
                                    .selectable_label(self.selected == index, &obj.name)
                                    .clicked()
                                {
                                    self.selected = index;
                                }
                            });
                            if self.selected == index {
                                changed |= ui.checkbox(&mut obj.wire, "Wireframe").changed();
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut obj.opacity, 0.0..=1.0)
                                            .text("Opacity"),
                                    )
                                    .changed();
                                ui.horizontal(|ui| {
                                    let mut color =
                                        obj.color.unwrap_or(self.vertices[obj.range.start].color);
                                    if ui.color_edit_button_rgb(&mut color).changed() {
                                        obj.color = Some(color);
                                        changed = true;
                                    }
                                    if ui.button("Original color").clicked() {
                                        obj.color = None;
                                        changed = true;
                                    }
                                });
                            }
                            if changed {
                                obj.upload(&self.vertices, gpu, &self.render_state.queue);
                            }
                        }
                    }
                    ui.separator();
                    ui.heading("Python");
                    self.source
                        .ui(ui, self.objects.get(self.selected).map(|o| o.name.as_str()));
                });
            });
    }
}

impl eframe::App for Preview {
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let Some(watcher) = &self.watcher else {
            return;
        };
        let result = match watcher.updates.try_recv() {
            Ok(result) => result.map_err(|err| err.to_string()),
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.watcher = None;
                Err("The model watcher stopped.".into())
            }
        };
        match result.and_then(|mesh| {
            let gpu = ModelGpu::new(&self.render_state, &mesh.vertices).map_err(str::to_owned)?;
            let mut previous: std::collections::HashMap<_, _> = self
                .objects
                .drain(..)
                .map(|obj| (obj.name.clone(), obj))
                .collect();
            self.objects = mesh
                .objects
                .into_iter()
                .map(|(name, range)| {
                    if let Some(mut object) = previous.remove(&name) {
                        object.range = range;
                        if !object.visible
                            || object.wire
                            || object.opacity < 1.
                            || object.color.is_some()
                        {
                            object.upload(&mesh.vertices, &gpu, &self.render_state.queue);
                        }
                        return object;
                    }
                    Object {
                        name,
                        range,
                        visible: true,
                        opacity: 1.,
                        wire: false,
                        color: None,
                    }
                })
                .collect();
            self.vertices = mesh.vertices;
            self.selected = self.selected.min(self.objects.len().saturating_sub(1));
            Ok((gpu, mesh.skipped_faces))
        }) {
            Ok((gpu, skipped_faces)) => {
                self.model = Model::Ready(Arc::new(gpu));
                self.error.replace(None);
                self.reload_error = None;
                self.skipped_faces = skipped_faces;
            }
            Err(err) if matches!(self.model, Model::Ready(_)) => self.reload_error = Some(err),
            Err(err) => {
                self.error.replace(Some(err));
                self.model = Model::Failed;
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("toolbar")
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(31, 38, 47))
                    .inner_margin(12),
            )
            .show(ui, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            matches!(self.model, Model::Ready(_)),
                            egui::Button::new("Reset view"),
                        )
                        .clicked()
                    {
                        self.camera = Camera::default();
                    }
                    if let Some(message) = &self.reload_error {
                        ui.colored_label(ui.visuals().warn_fg_color, "Reload failed")
                            .on_hover_text(message);
                    }
                    if !self.skipped_faces.is_empty() {
                        ui.colored_label(ui.visuals().warn_fg_color, "Incomplete STEP preview")
                            .on_hover_text(format!(
                                "{} face(s) could not be drawn. First issue: {}",
                                self.skipped_faces.len(),
                                self.skipped_faces[0]
                            ));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(&self.filename).strong())
                                .truncate(),
                        )
                        .on_hover_text(&self.filename);
                    });
                });
            });
        if matches!(self.model, Model::Ready(_)) {
            egui::Panel::bottom("controls")
                .frame(egui::Frame::new().fill(egui::Color32::from_rgb(31, 38, 47)).inner_margin(10))
                .show(ui, |ui| {
                    ui.label("Left drag to orbit  ·  Middle drag to pan  ·  Scroll or pinch to zoom  ·  Arrow keys and + / − with preview focused");
                });
        }
        self.inspector(ui);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(egui::Color32::from_rgb(20, 25, 32)))
            .show(ui, |ui| match &self.model {
                Model::Loading => {
                    ui.centered_and_justified(|ui| ui.label("Loading model…"));
                }
                Model::Ready(gpu) => {
                    let (rect, response) =
                        ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Image, true, "3D model preview")
                    });
                    if response.clicked() || response.drag_started() {
                        response.request_focus();
                    }
                    if response.dragged_by(egui::PointerButton::Middle) {
                        self.camera.pan(response.drag_delta(), rect.size());
                    } else if response.dragged_by(egui::PointerButton::Primary) {
                        self.camera.orbit(response.drag_delta() * 0.008);
                    }
                    if response.hovered() {
                        let factor =
                            ui.input(|i| i.zoom_delta() * (i.smooth_scroll_delta.y * 0.005).exp());
                        self.camera.zoom(factor);
                    }
                    if response.has_focus() {
                        ui.input(|input| keyboard_controls(input, &mut self.camera));
                    }
                    self.camera.paint(ui, rect, gpu);
                    if response.has_focus() {
                        ui.painter().rect_stroke(
                            rect,
                            0,
                            ui.visuals().selection.stroke,
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                Model::Failed => {
                    ui.vertical_centered(|ui| {
                        ui.add_space(32.0);
                        ui.heading("Could not load model");
                        if let Some(message) = self.error.borrow().as_deref() {
                            ui.label(message);
                        }
                        if ui.button("Close").clicked() {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                }
            });
    }
}

fn keyboard_controls(input: &egui::InputState, camera: &mut Camera) {
    use egui::Key;
    let direction = |positive, negative| {
        f32::from(u8::from(input.key_pressed(positive)))
            - f32::from(u8::from(input.key_pressed(negative)))
    };
    camera.orbit(
        0.12 * egui::vec2(
            direction(Key::ArrowRight, Key::ArrowLeft),
            direction(Key::ArrowDown, Key::ArrowUp),
        ),
    );
    let zoom_in = input.key_pressed(Key::Plus) || input.key_pressed(Key::Equals);
    let zoom_out = input.key_pressed(Key::Minus);
    camera.zoom(1.15_f32.powi(i32::from(zoom_in) - i32::from(zoom_out)));
}
