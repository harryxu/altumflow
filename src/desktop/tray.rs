use std::{env, fs, os::unix::fs::symlink};

use anyhow::{Context as _, Result};
use async_channel::Sender;
use ksni::{Icon, MenuItem, Tray, TrayMethods as _, menu::StandardItem};
use resvg::{tiny_skia, usvg};

use super::{APP_ID, Command};

const SYMBOLIC_ICON_NAME: &str = "altumflow-symbolic";
const TRAY_ICON_SVG: &[u8] = include_bytes!("../../assets/tray-icon.svg");

struct AltumflowTray {
    commands: Sender<Command>,
    icon_theme_path: String,
    icons: Vec<Icon>,
}

impl Tray for AltumflowTray {
    fn id(&self) -> String {
        APP_ID.into()
    }

    fn title(&self) -> String {
        "Altumflow".into()
    }

    fn icon_name(&self) -> String {
        if self.icon_theme_path.is_empty() {
            String::new()
        } else {
            SYMBOLIC_ICON_NAME.into()
        }
    }

    fn icon_theme_path(&self) -> String {
        self.icon_theme_path.clone()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        self.icons.clone()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.commands.try_send(Command::Translate);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        [
            ("Open Translation", Command::Translate),
            ("Settings", Command::OpenSettings),
            ("Quit", Command::Quit),
        ]
        .into_iter()
        .map(|(label, command)| {
            StandardItem {
                label: label.into(),
                activate: Box::new(move |tray: &mut Self| {
                    let _ = tray.commands.try_send(command);
                }),
                ..Default::default()
            }
            .into()
        })
        .collect()
    }
}

pub fn prepare_symbolic_icon() -> Result<tempfile::TempDir> {
    let runtime =
        env::var("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is required for the icon")?;
    let directory = tempfile::Builder::new()
        .prefix("altumflow-tray-")
        .tempdir_in(runtime)?;
    let svg_name = format!("{SYMBOLIC_ICON_NAME}.svg");
    fs::write(directory.path().join(&svg_name), TRAY_ICON_SVG)?;
    // Quickshell loads the exact icon name when looking in IconThemePath.
    symlink(svg_name, directory.path().join(SYMBOLIC_ICON_NAME))?;
    Ok(directory)
}

pub async fn run(commands: Sender<Command>, icon_theme_path: String) -> Result<()> {
    let tree = usvg::Tree::from_data(TRAY_ICON_SVG, &usvg::Options::default())
        .context("Could not parse the tray icon SVG")?;
    let icons = [1, 2]
        .into_iter()
        .map(|scale| render_icon(&tree, scale))
        .collect::<Result<_>>()?;
    let tray = AltumflowTray {
        commands: commands.clone(),
        icon_theme_path,
        icons,
    }
    .assume_sni_available(true)
    .spawn()
    .await?;
    commands.closed().await;
    tray.shutdown().await;
    Ok(())
}

fn render_icon(tree: &usvg::Tree, scale: u32) -> Result<Icon> {
    let size = tree.size().to_int_size();
    let width = size.width() * scale;
    let height = size.height() * scale;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).context("Invalid tray icon size")?;
    let scale = scale as f32;
    resvg::render(
        tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // StatusNotifierItem expects unpremultiplied, big-endian ARGB pixels.
    let data = pixmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.alpha(), color.red(), color.green(), color.blue()]
        })
        .collect();
    Ok(Icon {
        width: width as i32,
        height: height as i32,
        data,
    })
}
