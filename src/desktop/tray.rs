use anyhow::Result;
use async_channel::Sender;
use ksni::{Icon, MenuItem, Tray, TrayMethods as _, menu::StandardItem};

use super::{APP_ID, Command};

const SMALL_ICON_BYTES: usize = 16 * 16 * 4;
const ICON_BYTES: usize = SMALL_ICON_BYTES + 32 * 32 * 4;

// Rasterized from assets/tray-icon.svg. The asset contains the 16px and 32px
// images in order, with one unpremultiplied ARGB pixel per four bytes.
const ICON: &[u8; ICON_BYTES] = include_bytes!("../../assets/tray-icon.argb");

struct AltumflowTray {
    commands: Sender<Command>,
}

impl Tray for AltumflowTray {
    fn id(&self) -> String {
        APP_ID.into()
    }

    fn title(&self) -> String {
        "Altumflow".into()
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

pub async fn run(commands: Sender<Command>) -> Result<()> {
    let tray = AltumflowTray {
        commands: commands.clone(),
    }
    .assume_sni_available(true)
    .spawn()
    .await?;
    commands.closed().await;
    tray.shutdown().await;
    Ok(())
}
