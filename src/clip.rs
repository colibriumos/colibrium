//! Putting something on the clipboard and keeping it there.
//!
//! What is copied stays with the program that offered it: when another
//! program pastes, the compositor asks that one for the bytes. So a program
//! of the desktop's own stays behind with them, until something else is
//! copied. It speaks the compositor's protocol for clipboard managers, which
//! a program held apart is not given.
use std::{
    fs::File,
    io::{self, Read, Write},
    os::fd::{AsFd, AsRawFd},
    sync::Arc,
    thread,
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_seat::WlSeat},
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::{self, ExtDataControlOfferV1},
    ext_data_control_source_v1::{self, ExtDataControlSourceV1},
};

/// What is offered, and whether something else has been copied since.
struct Kept {
    bytes: Arc<Vec<u8>>,
    over: bool,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Kept {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtDataControlSourceV1, ()> for Kept {
    fn event(
        kept: &mut Self,
        _: &ExtDataControlSourceV1,
        event: ext_data_control_source_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            // A program pastes. It may read slowly or not at all, so the
            // bytes are written apart from the loop that hears the end.
            ext_data_control_source_v1::Event::Send { fd, .. } => {
                let bytes = kept.bytes.clone();
                thread::spawn(move || {
                    let _ = File::from(fd).write_all(&bytes);
                });
            }
            ext_data_control_source_v1::Event::Cancelled => kept.over = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtDataControlDeviceV1, ()> for Kept {
    fn event(
        kept: &mut Self,
        _: &ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            // What others copy is told here too. This program reads none of it.
            ext_data_control_device_v1::Event::Selection { id: Some(offer) }
            | ext_data_control_device_v1::Event::PrimarySelection { id: Some(offer) } => {
                offer.destroy();
            }
            ext_data_control_device_v1::Event::Finished => kept.over = true,
            _ => {}
        }
    }

    event_created_child!(Kept, ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
    ]);
}

delegate_noop!(Kept: ExtDataControlManagerV1);
delegate_noop!(Kept: ignore ExtDataControlOfferV1);
delegate_noop!(Kept: ignore WlSeat);

/// Puts `bytes` on the clipboard as each of `kinds`, such as "image/png",
/// and returns once something else has been copied.
pub fn offer(kinds: &[&str], bytes: Vec<u8>) -> Result<(), &'static str> {
    offer_then(kinds, bytes, || {})
}

/// The same, and calls `there` once the compositor has it: from then on a
/// paste gives these bytes.
pub fn offer_then(
    kinds: &[&str],
    bytes: Vec<u8>,
    there: impl FnOnce(),
) -> Result<(), &'static str> {
    let refused = "The compositor did not take what was copied.";
    let connection = Connection::connect_to_env().map_err(|_| "There is no display to copy on.")?;
    let (globals, mut queue) = registry_queue_init::<Kept>(&connection).map_err(|_| refused)?;
    let handle = queue.handle();
    let manager: ExtDataControlManagerV1 = globals
        .bind(&handle, 1..=1, ())
        .map_err(|_| "This compositor has no clipboard a program can keep.")?;
    let seat: WlSeat = globals.bind(&handle, 1..=1, ()).map_err(|_| refused)?;
    let device = manager.get_data_device(&seat, &handle, ());
    let source = manager.create_data_source(&handle, ());
    for kind in kinds {
        source.offer((*kind).to_owned());
    }
    device.set_selection(Some(&source));
    let mut kept = Kept {
        bytes: Arc::new(bytes),
        over: false,
    };
    // The compositor answers this after it has taken the line above.
    queue.roundtrip(&mut kept).map_err(|_| refused)?;
    there();
    while !kept.over {
        queue.blocking_dispatch(&mut kept).map_err(|_| refused)?;
    }
    Ok(())
}

/// What the compositor says is on the clipboard: each thing offered with
/// the kinds it comes as, and which of them is the one copied last.
#[derive(Default)]
struct Seen {
    offers: Vec<(ExtDataControlOfferV1, Vec<String>)>,
    /// `Some` once the compositor has said, `Some(None)` for nothing copied.
    copied: Option<Option<ExtDataControlOfferV1>>,
    /// The compositor has taken the clipboard away from this program.
    over: bool,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Seen {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtDataControlOfferV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        offer: &ExtDataControlOfferV1,
        event: ext_data_control_offer_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_data_control_offer_v1::Event::Offer { mime_type } = event
            && let Some((_, kinds)) = seen.offers.iter_mut().find(|(known, _)| known == offer)
        {
            kinds.push(mime_type);
        }
    }
}

impl Dispatch<ExtDataControlDeviceV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_device_v1::Event::DataOffer { id } => seen.offers.push((id, vec![])),
            ext_data_control_device_v1::Event::Selection { id } => seen.copied = Some(id),
            // What is only selected, not copied, is not looked at.
            ext_data_control_device_v1::Event::PrimarySelection { id: Some(offer) } => {
                seen.offers.retain(|(known, _)| *known != offer);
                offer.destroy();
            }
            ext_data_control_device_v1::Event::Finished => seen.over = true,
            _ => {}
        }
    }

    event_created_child!(Seen, ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
    ]);
}

delegate_noop!(Seen: ExtDataControlManagerV1);
delegate_noop!(Seen: ignore WlSeat);

/// What is on the clipboard now, as `kind`. `None` when nothing is copied,
/// or what is copied does not come as that kind.
pub fn read(kind: &str) -> io::Result<Option<Vec<u8>>> {
    fn other<E>(_: E) -> io::Error {
        io::Error::other("the compositor has no clipboard a program can read")
    }
    let connection = Connection::connect_to_env().map_err(other)?;
    let (globals, mut queue) = registry_queue_init::<Seen>(&connection).map_err(other)?;
    let handle = queue.handle();
    let manager: ExtDataControlManagerV1 = globals.bind(&handle, 1..=1, ()).map_err(other)?;
    let seat: WlSeat = globals.bind(&handle, 1..=1, ()).map_err(other)?;
    let _device = manager.get_data_device(&seat, &handle, ());
    let mut seen = Seen::default();
    while seen.copied.is_none() {
        queue.blocking_dispatch(&mut seen).map_err(other)?;
    }
    let Some(Some(copied)) = seen.copied.take() else {
        return Ok(None);
    };
    let comes = |(offer, kinds): &(ExtDataControlOfferV1, Vec<String>)| {
        *offer == copied && kinds.iter().any(|known| known == kind)
    };
    if !seen.offers.iter().any(comes) {
        return Ok(None);
    }
    let (mut from, to) = io::pipe()?;
    copied.receive(kind.to_owned(), to.as_fd());
    queue.roundtrip(&mut seen).map_err(other)?;
    // Closed here, the pipe ends when the program that copied has written all of it.
    drop(to);
    let mut bytes = Vec::new();
    from.read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

/// How long a program may take to hand over each piece of what it copied.
const PATIENCE: i32 = 3000;

/// Reads what a program writes into a pipe, to its end. `None` when it is
/// more than `most` bytes, or the program stops writing for too long: a
/// program that never writes must not stop the desktop hearing the next copy.
fn taken(mut from: io::PipeReader, most: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut piece = vec![0; 64 << 10];
    loop {
        let mut wait = libc::pollfd {
            fd: from.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `wait` is one whole entry, and the pipe is open while `from` lives.
        if unsafe { libc::poll(&mut wait, 1, PATIENCE) } <= 0 {
            return None;
        }
        match from.read(&mut piece) {
            Ok(0) => return Some(bytes),
            Ok(read) if bytes.len() + read <= most => bytes.extend(&piece[..read]),
            _ => return None,
        }
    }
}

/// Hears every copy, for as long as the session lasts. `wanted` is given
/// the kinds a copy comes as and says which one to read, with a word of its
/// own about it, or `None` to leave it unread. `copied` is given that word
/// and the bytes. Nothing is read of a copy that is not wanted.
pub fn watch<What>(
    most: usize,
    wanted: impl Fn(&[String]) -> Option<(What, &'static str)>,
    mut copied: impl FnMut(What, Vec<u8>),
) -> io::Result<()> {
    fn other<E>(_: E) -> io::Error {
        io::Error::other("the compositor has no clipboard a program can read")
    }
    let connection = Connection::connect_to_env().map_err(other)?;
    let (globals, mut queue) = registry_queue_init::<Seen>(&connection).map_err(other)?;
    let handle = queue.handle();
    let manager: ExtDataControlManagerV1 = globals.bind(&handle, 1..=1, ()).map_err(other)?;
    let seat: WlSeat = globals.bind(&handle, 1..=1, ()).map_err(other)?;
    let _device = manager.get_data_device(&seat, &handle, ());
    let mut seen = Seen::default();
    while !seen.over {
        queue.blocking_dispatch(&mut seen).map_err(other)?;
        let Some(now) = seen.copied.take() else {
            continue;
        };
        // Whatever was offered before is over.
        let offers = std::mem::take(&mut seen.offers);
        let kinds = now.as_ref().and_then(|now| {
            let (_, kinds) = offers.iter().find(|(offer, _)| offer == now)?;
            Some(kinds.clone())
        });
        if let (Some(now), Some((what, kind))) = (&now, kinds.as_deref().and_then(&wanted)) {
            let (from, to) = io::pipe()?;
            now.receive(kind.to_owned(), to.as_fd());
            connection.flush().map_err(other)?;
            // Closed here, the pipe ends when the program that copied has written all of it.
            drop(to);
            if let Some(bytes) = taken(from, most) {
                copied(what, bytes);
            }
        }
        for (offer, _) in offers {
            offer.destroy();
        }
    }
    Ok(())
}
