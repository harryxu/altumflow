use std::{
    fs::File,
    io::Read,
    os::fd::{AsFd, BorrowedFd},
    sync::Mutex,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, bail};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry::WlRegistry, wl_seat::WlSeat},
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1 as ext_device, ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1 as ext_offer,
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1 as wlr_device,
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1 as wlr_offer,
};
use wl_clipboard_rs::paste::{MimeType, select_mime_type};

use crate::translation::MAX_SOURCE_BYTES;

const SELECTION_TIMEOUT: Duration = Duration::from_millis(350);

#[derive(Default)]
pub struct Selection {
    session: Option<Session>,
}

impl Selection {
    pub fn capture(&mut self) -> Result<Option<String>> {
        if self.session.is_none() {
            self.session = Session::connect()?;
        }
        let Some(session) = &mut self.session else {
            return Ok(None);
        };
        let result = session.capture();
        if session.state.finished {
            self.session = None;
        }
        result
    }
}

struct Session {
    queue: EventQueue<Offers>,
    state: Offers,
}

impl Session {
    fn connect() -> Result<Option<Self>> {
        let connection = Connection::connect_to_env().context("Could not connect to Wayland")?;
        let (globals, queue) = registry_queue_init(&connection)?;
        let handle = queue.handle();
        let globals_registry = globals.registry();
        let Some(seat) = globals.contents().with_list(|globals| {
            globals
                .iter()
                .find(|global| global.interface == WlSeat::interface().name)
                .map(|global| globals_registry.bind::<WlSeat, _, _>(global.name, 1, &handle, ()))
        }) else {
            return Ok(None);
        };

        if let Ok(manager) = globals.bind::<ExtDataControlManagerV1, _, _>(&handle, 1..=1, ()) {
            manager.get_data_device(&seat, &handle, ());
        } else {
            let manager: ZwlrDataControlManagerV1 = globals
                .bind(&handle, 2..=2, ())
                .context("The compositor does not support reading the primary selection")?;
            manager.get_data_device(&seat, &handle, ());
        }

        Ok(Some(Self {
            queue,
            state: Offers::default(),
        }))
    }

    fn capture(&mut self) -> Result<Option<String>> {
        // The same connection sees each offer once, even when the compositor keeps it
        // after the application clears the visible highlight.
        if let Err(error) = self.queue.roundtrip(&mut self.state) {
            self.state.finished = true;
            return Err(error.into());
        }
        let Some(offer) = self.state.primary.take() else {
            return Ok(None);
        };
        let Some(mime) = select_mime_type(offer.mime_types(), MimeType::Text) else {
            return Ok(None);
        };

        let (read, write) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)?;
        offer.receive(mime, write.as_fd());
        drop(write);
        drop(offer);
        self.queue.flush()?;
        read_text(File::from(read))
    }
}

#[derive(Default)]
struct Offers {
    primary: Option<Offer>,
    finished: bool,
}

impl Dispatch<WlRegistry, GlobalListContents> for Offers {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wayland_client::protocol::wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(Offers: ignore WlSeat);
delegate_noop!(Offers: ignore ExtDataControlManagerV1);
delegate_noop!(Offers: ignore ZwlrDataControlManagerV1);

type MimeTypes = Mutex<Vec<String>>;

enum Offer {
    Ext(ext_offer::ExtDataControlOfferV1),
    Wlr(wlr_offer::ZwlrDataControlOfferV1),
}

impl Offer {
    fn mime_types(&self) -> Vec<String> {
        let types = match self {
            Self::Ext(offer) => offer.data::<MimeTypes>(),
            Self::Wlr(offer) => offer.data::<MimeTypes>(),
        };
        std::mem::take(
            &mut *types
                .expect("offer MIME types are registered")
                .lock()
                .unwrap(),
        )
    }

    fn receive(&self, mime: String, fd: BorrowedFd<'_>) {
        match self {
            Self::Ext(offer) => offer.receive(mime, fd),
            Self::Wlr(offer) => offer.receive(mime, fd),
        }
    }
}

impl Drop for Offer {
    fn drop(&mut self) {
        match self {
            Self::Ext(offer) => offer.destroy(),
            Self::Wlr(offer) => offer.destroy(),
        }
    }
}

macro_rules! dispatch_offers {
    ($device:ident::$device_type:ident, $offer:ident::$offer_type:ident, $variant:ident) => {
        impl Dispatch<$device::$device_type, ()> for Offers {
            event_created_child!(Offers, $device::$device_type, [
                $device::EVT_DATA_OFFER_OPCODE => ($offer::$offer_type, MimeTypes::default()),
            ]);

            fn event(
                state: &mut Self,
                device: &$device::$device_type,
                event: $device::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                match event {
                    $device::Event::PrimarySelection { id } => {
                        state.primary = id.map(Offer::$variant);
                    }
                    $device::Event::Selection { id: Some(offer) } => offer.destroy(),
                    $device::Event::Finished => {
                        state.primary = None;
                        state.finished = true;
                        device.destroy();
                    }
                    _ => {}
                }
            }
        }

        impl Dispatch<$offer::$offer_type, MimeTypes> for Offers {
            fn event(
                _: &mut Self,
                _: &$offer::$offer_type,
                event: $offer::Event,
                mime_types: &MimeTypes,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                if let $offer::Event::Offer { mime_type } = event {
                    mime_types.lock().unwrap().push(mime_type);
                }
            }
        }
    };
}

dispatch_offers!(
    ext_device::ExtDataControlDeviceV1,
    ext_offer::ExtDataControlOfferV1,
    Ext
);
dispatch_offers!(
    wlr_device::ZwlrDataControlDeviceV1,
    wlr_offer::ZwlrDataControlOfferV1,
    Wlr
);

fn read_text(mut pipe: File) -> Result<Option<String>> {
    let mut bytes = Vec::new();
    let deadline = Instant::now() + SELECTION_TIMEOUT;
    let mut buffer = [0; 8192];
    loop {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};

        let remaining = deadline.saturating_duration_since(Instant::now());
        let timeout = Timespec::try_from(remaining)?;
        let mut descriptor = [PollFd::new(&pipe, PollFlags::IN)];
        match poll(&mut descriptor, Some(&timeout)) {
            Ok(0) => bail!("The selection did not respond. Copy the text and paste it here."),
            Err(rustix::io::Errno::INTR) => continue,
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
        let count = pipe.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        if bytes.len() + count > MAX_SOURCE_BYTES {
            bail!("The selection is too long. Select a shorter passage.");
        }
        bytes.extend_from_slice(&buffer[..count]);
    }
    let source = String::from_utf8(bytes).context("The selection is not valid UTF-8 text")?;
    Ok((!source.trim().is_empty()).then_some(source))
}
