use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use anyhow::Result;
use async_channel::{Receiver, Sender};
use futures_lite::future::race;
use ksni::{Icon, MenuItem, Tray, TrayMethods as _, menu::StandardItem};

use super::{is_hyprland, is_omarchy};
use crate::desktop::{APP_ID, Command};

const SYMBOLIC_ICON_NAME: &str = "altumflow-symbolic";
const SYMBOLIC_ICON: &[u8] = include_bytes!("../../../assets/tray-icon-src.svg");
const SMALL_ICON_BYTES: usize = 16 * 16 * 4;
const ICON_BYTES: usize = SMALL_ICON_BYTES + 32 * 32 * 4;

// Rasterized from assets/tray-icon.svg. The asset contains the 16px and 32px
// images in order, with one unpremultiplied ARGB pixel per four bytes.
const ICON: &[u8; ICON_BYTES] = include_bytes!("../../../assets/tray-icon.argb");

struct AltumflowTray {
    commands: Sender<Command>,
    symbolic_icon: bool,
}

impl AltumflowTray {
    fn new(commands: Sender<Command>, data_home: Option<&Path>) -> Self {
        let symbolic_icon = data_home.is_some_and(|data_home| {
            match install_symbolic_icon(&data_home.join("icons/hicolor/scalable/status")) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("Could not install the Altumflow symbolic tray icon: {error}");
                    false
                }
            }
        });
        Self {
            commands,
            symbolic_icon,
        }
    }
}

fn install_symbolic_icon(directory: &Path) -> io::Result<()> {
    let path = directory.join(format!("{SYMBOLIC_ICON_NAME}.svg"));
    if fs::read(&path).is_ok_and(|contents| contents == SYMBOLIC_ICON) {
        return Ok(());
    }

    fs::create_dir_all(directory)?;
    let pending = directory.join(format!(".{SYMBOLIC_ICON_NAME}.{}.tmp", std::process::id()));
    let result = fs::write(&pending, SYMBOLIC_ICON).and_then(|()| fs::rename(&pending, path));
    if result.is_err() {
        let _ = fs::remove_file(pending);
    }
    result
}

impl Tray for AltumflowTray {
    fn id(&self) -> String {
        APP_ID.into()
    }

    fn title(&self) -> String {
        "Altumflow".into()
    }

    fn icon_name(&self) -> String {
        if self.symbolic_icon {
            SYMBOLIC_ICON_NAME.into()
        } else {
            String::new()
        }
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        let (small, large) = ICON.split_at(SMALL_ICON_BYTES);
        [(16, small), (32, large)]
            .into_iter()
            .map(|(size, pixels)| Icon {
                width: size,
                height: size,
                data: pixels.to_vec(),
            })
            .collect()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.commands.try_send(Command::Translate);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let update = if super::tray_control().lock().unwrap().update_available {
            "● Update Available…"
        } else {
            "Check for Updates…"
        };
        [
            ("Open Translation", Command::Translate),
            ("Settings", Command::OpenSettings),
            (update, Command::CheckUpdates),
            ("About", Command::OpenAbout),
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

pub async fn run(
    commands: Sender<Command>,
    stop: Receiver<()>,
    changes: Receiver<()>,
) -> Result<()> {
    // Omarchy resolves the icon by name and paints it with the bar foreground.
    // Other hosts can continue to display the high-contrast pixmaps.
    let data_home = if is_hyprland() && is_omarchy() {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| env::home_dir().map(|home| home.join(".local/share")))
    } else {
        None
    };
    let tray = AltumflowTray::new(commands.clone(), data_home.as_deref())
        .assume_sni_available(true)
        .spawn()
        .await?;
    race(
        async {
            race(commands.closed(), async {
                while changes.recv().await.is_ok() {
                    tray.update(|_| ()).await;
                }
            })
            .await;
        },
        async {
            let _ = stop.recv().await;
        },
    )
    .await;
    tray.shutdown().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{fs, time::SystemTime};

    use super::*;

    #[test]
    fn publishes_symbolic_name_after_installing_the_svg() {
        let unique = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let data_home = std::env::temp_dir().join(format!("altumflow-tray-{unique}"));
        let tray = AltumflowTray::new(async_channel::bounded(1).0, Some(&data_home));
        assert_eq!(tray.icon_name(), "altumflow-symbolic");
        assert_eq!(
            fs::read(data_home.join("icons/hicolor/scalable/status/altumflow-symbolic.svg"))
                .unwrap(),
            include_bytes!("../../../assets/tray-icon-src.svg")
        );
        fs::remove_dir_all(data_home).unwrap();
    }

    #[test]
    fn keeps_pixmaps_when_symbolic_icon_is_unavailable() {
        let (sender, _receiver) = async_channel::bounded(1);
        let tray = AltumflowTray::new(sender.clone(), None);
        let blocked = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let tray_with_failed_install = AltumflowTray::new(sender, Some(&blocked));
        for tray in [tray, tray_with_failed_install] {
            assert!(tray.icon_name().is_empty());
            let icons = tray.icon_pixmap();
            assert_eq!(icons.len(), 2);
            assert_eq!((icons[0].width, icons[0].height), (16, 16));
            assert_eq!((icons[1].width, icons[1].height), (32, 32));
        }
    }
}
