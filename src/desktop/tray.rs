use std::env;

use anyhow::Result;
use ashpd::desktop::settings::{ColorScheme, Settings};
use async_channel::Sender;
use futures_lite::{StreamExt as _, future::race, stream};
use ksni::{Handle, Icon, MenuItem, Tray, TrayMethods as _, menu::StandardItem};

use super::{APP_ID, Command};

const SMALL_ICON_BYTES: usize = 16 * 16 * 4;
const ICON_BYTES: usize = SMALL_ICON_BYTES + 32 * 32 * 4;

// Rasterized from assets/tray-icon.svg. Each asset contains the 16px and 32px
// images in order, with one unpremultiplied ARGB pixel per four bytes.
const BLACK_ICON: &[u8; ICON_BYTES] = include_bytes!("../../assets/tray-icon-black.argb");
const WHITE_ICON: &[u8; ICON_BYTES] = include_bytes!("../../assets/tray-icon-white.argb");

#[derive(Clone, Copy)]
enum IconColor {
    Black,
    White,
}

struct AltumflowTray {
    commands: Sender<Command>,
    color: IconColor,
}

impl Tray for AltumflowTray {
    fn id(&self) -> String {
        APP_ID.into()
    }

    fn title(&self) -> String {
        "Altumflow".into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        let bytes = match self.color {
            IconColor::Black => BLACK_ICON,
            IconColor::White => WHITE_ICON,
        };
        let (small, large) = bytes.split_at(SMALL_ICON_BYTES);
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
    let override_color = match env::var("ALTUMFLOW_TRAY_ICON").as_deref() {
        Ok("black") => Some(IconColor::Black),
        Ok("white") => Some(IconColor::White),
        _ => None,
    };
    let tray = AltumflowTray {
        commands: commands.clone(),
        color: override_color.unwrap_or(IconColor::Black),
    }
    .assume_sni_available(true)
    .spawn()
    .await?;
    if override_color.is_none() {
        race(commands.closed(), async {
            let _ = follow_system_appearance(&tray).await;
        })
        .await;
    }
    commands.closed().await;
    tray.shutdown().await;
    Ok(())
}

async fn follow_system_appearance(tray: &Handle<AltumflowTray>) -> Result<()> {
    let settings = Settings::new().await?;
    let changes = settings.receive_color_scheme_changed().await?;
    let mut schemes = stream::iter(settings.color_scheme().await.ok()).chain(changes);
    while let Some(scheme) = schemes.next().await {
        let color = match scheme {
            ColorScheme::PreferDark => IconColor::White,
            _ => IconColor::Black,
        };
        tray.update(|tray| tray.color = color).await;
    }
    Ok(())
}
