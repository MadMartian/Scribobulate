//! The session bus: a question put to the bus itself, and an application ID claimed while
//! running, where `GApplication` holds IDs as bus names (Linux and Windows).
//!
//! **A second ID is a second `GApplication`.** GLib cannot change a registered
//! application's ID, so a claim registers a small [`gio::Application`] under the new one in
//! this process. Whatever reaches it (files, a bare launch, a remote action) is handed to
//! the handler the application supplies, with the platform data that came with it. The ID
//! given up is released on the application's own connection, which `GApplication` offers no
//! call for. The first ID is taken back with `RequestName`, its objects being exported
//! still.
//!
//! **Giving up a name is two steps** ([`Identity::let_go`]). The name is released first, and
//! the bus's answer is waited for, so that nothing more is sent to it. Its proxy stays
//! exported until the main context has handled what had already arrived, and is dropped
//! from an idle, and never while it is delivering: a launch already answered is not lost,
//! and a claim committed from inside a delivery frees nothing GLib is using. Claimed again
//! before then, the same proxy takes the name back.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gio::prelude::*;
use gio::subclass::prelude::*;
use glib::Variant;

use crate::identity::{Arrival, ClaimError, Delivery, RemoteAction};
use crate::name::{app_id_for, SessionName};

/// How long the session bus may take to answer a question put to the bus itself.
const BUS_TIMEOUT_MS: i32 = 1000;

/// `RequestName`'s flag: refuse rather than queue.
const DO_NOT_QUEUE: u32 = 4;
/// `RequestName`'s answers: the name is ours, was held by another, was ours already.
const PRIMARY_OWNER: u32 = 1;
const IN_USE: u32 = 3;
const ALREADY_OWNER: u32 = 4;

/// Ask the session bus itself, which answers whatever state the applications on it are in.
pub fn ask<T: glib::variant::FromVariant>(
    bus: &gio::DBusConnection,
    method: &str,
    arguments: &Variant,
) -> Option<T> {
    bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        method,
        Some(arguments),
        None,
        gio::DBusCallFlags::NONE,
        BUS_TIMEOUT_MS,
        gio::Cancellable::NONE,
    )
    .inspect_err(|error| log::warn!("the session bus did not answer {method}: {error}"))
    .ok()?
    .try_child_value(0)?
    .get()
}

type Handler = Rc<dyn Fn(Delivery)>;

mod imp {
    use super::*;
    use std::cell::OnceCell;

    #[derive(Default)]
    pub struct Proxy {
        pub(super) handler: OnceCell<Handler>,
        /// The platform data of the message being delivered.
        pub(super) data: RefCell<Option<Variant>>,
        /// How many messages are being delivered, one inside another.
        pub(super) delivering: Cell<u32>,
        /// Where this one waits to be dropped, once its name has been given up.
        pub(super) retired: RefCell<Weak<Retired>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Proxy {
        const NAME: &'static str = "ScribobulateSessionProxy";
        type Type = super::Proxy;
        type ParentType = gio::Application;

        fn class_init(klass: &mut Self::Class) {
            // GLib unregisters an application that was never run as it finalizes it, and
            // gtk-rs's trampoline for `dbus_unregister` then reaches into an object with no
            // references left, which panics. So both D-Bus vfuncs go back to GLib's own.
            // SAFETY: `Self::Class` is `#[repr(C)]` and begins with `GApplicationClass`,
            // and the parent class outlives this call; gtk-rs has installed its
            // trampolines before this runs.
            unsafe {
                let base = glib::gobject_ffi::g_type_class_ref(gio::ffi::g_application_get_type())
                    .cast::<gio::ffi::GApplicationClass>();
                let class = (klass as *mut Self::Class).cast::<gio::ffi::GApplicationClass>();
                (*class).dbus_register = (*base).dbus_register;
                (*class).dbus_unregister = (*base).dbus_unregister;
                glib::gobject_ffi::g_type_class_unref(base.cast());
            }
        }
    }

    impl ObjectImpl for Proxy {}

    impl ApplicationImpl for Proxy {
        fn before_emit(&self, platform_data: &Variant) {
            self.delivering.set(self.delivering.get() + 1);
            *self.data.borrow_mut() = Some(platform_data.clone());
        }

        fn after_emit(&self, _platform_data: &Variant) {
            self.data.borrow_mut().take();
            self.delivering.set(self.delivering.get().saturating_sub(1));
            if self.delivering.get() == 0 {
                if let Some(retired) = self.retired.borrow().upgrade() {
                    retired.sweep_later();
                }
            }
        }

        fn activate(&self) {
            self.hand_on(Arrival::Activate);
        }

        fn open(&self, files: &[gio::File], hint: &str) {
            self.hand_on(Arrival::Open {
                files: files.to_vec(),
                hint: hint.to_owned(),
            });
        }
    }

    impl Proxy {
        pub(super) fn hand_on(&self, arrival: Arrival) {
            let platform_data = self.data.borrow().clone();
            if let Some(handler) = self.handler.get() {
                handler(Delivery {
                    arrival,
                    platform_data,
                });
            }
        }
    }
}

glib::wrapper! {
    /// The second application under another ID. Public only as GObject types must be.
    #[doc(hidden)]
    pub struct Proxy(ObjectSubclass<imp::Proxy>)
        @extends gio::Application,
        @implements gio::ActionGroup, gio::ActionMap;
}

impl Proxy {
    /// Register under `id` and hand what arrives to `handler`. Refused when another
    /// process holds `id`, and then nothing is left behind.
    fn register_as(
        bus: &gio::DBusConnection,
        id: &str,
        actions: &[RemoteAction],
        handler: Handler,
    ) -> Result<Self, ClaimError> {
        // A service: a held name fails the registration, rather than making this a
        // remote of the holder, which first asks it for its actions and waits.
        let proxy: Self = glib::Object::builder()
            .property("application-id", id)
            .property(
                "flags",
                gio::ApplicationFlags::HANDLES_OPEN | gio::ApplicationFlags::IS_SERVICE,
            )
            .build();
        // Set once, on an object just built.
        let _ = proxy.imp().handler.set(handler);
        for action in actions {
            let exported = gio::SimpleAction::new(action.name, action.parameter.as_deref());
            let to = proxy.downgrade();
            let name = action.name;
            exported.connect_activate(move |_, parameter| {
                if let Some(proxy) = to.upgrade() {
                    proxy.imp().hand_on(Arrival::Action {
                        name: name.to_owned(),
                        parameter: parameter.cloned(),
                    });
                }
            });
            proxy.add_action(&exported);
        }
        if let Err(error) = proxy.register(gio::Cancellable::NONE) {
            // A RequestName that was not answered in time may still be granted.
            release_name(bus, id);
            let held = ask::<bool>(bus, "NameHasOwner", &(id,).to_variant()) == Some(true);
            return Err(if held {
                ClaimError::Held
            } else {
                ClaimError::Unavailable(error.to_string())
            });
        }
        if proxy.dbus_connection().is_none() {
            return Err(ClaimError::Unavailable("there is no session bus".into()));
        }
        Ok(proxy)
    }
}

/// The proxies whose names have been given up and which are not dropped yet.
struct Retired {
    proxies: RefCell<Vec<Proxy>>,
    /// The context the proxies are dispatched on.
    context: glib::MainContext,
}

impl Retired {
    fn add(self: &Rc<Self>, proxy: Proxy) {
        proxy.imp().retired.replace(Rc::downgrade(self));
        self.proxies.borrow_mut().push(proxy);
        self.sweep_later();
    }

    /// The proxy still exported under `id`, if there is one.
    fn holding(&self, id: &str) -> Option<Proxy> {
        let holds = |proxy: &&Proxy| proxy.application_id().is_some_and(|held| held == id);
        self.proxies.borrow().iter().find(holds).cloned()
    }

    /// Drop, once what has arrived is handled, the proxies that are not delivering. An
    /// idle's priority is below that of a delivery, so every one queued goes first.
    fn sweep_later(self: &Rc<Self>) {
        let retired = Rc::downgrade(self);
        let retired = glib::thread_guard::ThreadGuard::new(retired);
        glib::idle_source_new(
            Some("session-retired"),
            glib::Priority::DEFAULT_IDLE,
            move || {
                if let Some(retired) = retired.get_ref().upgrade() {
                    retired.sweep();
                }
                glib::ControlFlow::Break
            },
        )
        .attach(Some(&self.context));
    }

    fn sweep(&self) {
        let (kept, dropped): (Vec<_>, Vec<_>) = self
            .proxies
            .take()
            .into_iter()
            .partition(|proxy| proxy.imp().delivering.get() > 0);
        self.proxies.replace(kept);
        // Outside the borrow: dropping one unregisters it.
        drop(dropped);
    }
}

/// An ID this process holds, or has claimed.
struct Named {
    id: String,
    /// What is exported under it; `None` for the application's own ID, which the
    /// application exports itself.
    proxy: Option<Proxy>,
}

/// Give `id` back to the bus, and wait for it to say so.
fn release_name(bus: &gio::DBusConnection, id: &str) {
    ask::<u32>(bus, "ReleaseName", &(id,).to_variant());
}

/// Ask the bus for `id`, for a name whose objects are exported already.
fn request_name(bus: &gio::DBusConnection, id: &str) -> Result<(), ClaimError> {
    match ask::<u32>(bus, "RequestName", &(id, DO_NOT_QUEUE).to_variant()) {
        Some(PRIMARY_OWNER | ALREADY_OWNER) => Ok(()),
        Some(IN_USE) => Err(ClaimError::Held),
        answer => {
            // Unanswered, the bus may still carry it out: take it back.
            release_name(bus, id);
            Err(ClaimError::Unavailable(format!(
                "the session bus answered {answer:?}"
            )))
        }
    }
}

/// The application ID a running copy answers to, and the means to change it. Keep it as
/// long as the process runs: dropping it drops its proxies at once, with whatever is
/// queued for them, and must never happen inside a delivery.
pub struct Identity {
    app: gio::Application,
    /// The ID the application was registered with, whose objects it exports itself.
    own: String,
    base: String,
    actions: Vec<RemoteAction>,
    handler: Handler,
    held: Named,
    retired: Rc<Retired>,
}

/// An ID claimed and not yet moved to: [`commit`](Claim::commit) gives up the one held
/// before, dropping it gives this one back.
#[must_use]
pub struct Claim<'a> {
    identity: &'a mut Identity,
    /// `None` when the ID is the one held already, or once committed.
    taken: Option<Named>,
    #[cfg(windows)]
    published: Option<Result<crate::platform::win32::Published, u32>>,
}

impl Identity {
    /// The identity of `app`, which is registered, among the IDs made of `base` and a
    /// session's name. What a later ID receives goes to `handler`; `actions` are the
    /// remote actions a launch asks of a running copy. Both are used on the thread's
    /// default main context, which must be the one the main loop runs.
    pub fn new(
        app: &gio::Application,
        base: &str,
        actions: Vec<RemoteAction>,
        handler: impl Fn(Delivery) + 'static,
    ) -> Self {
        let own: String = app.application_id().map(Into::into).unwrap_or_default();
        let holds_a_name = !app.flags().contains(gio::ApplicationFlags::NON_UNIQUE);
        Self {
            app: app.clone(),
            base: base.to_owned(),
            actions,
            handler: Rc::new(handler),
            held: Named {
                id: if holds_a_name {
                    own.clone()
                } else {
                    String::new()
                },
                proxy: None,
            },
            own,
            retired: Rc::new(Retired {
                proxies: RefCell::default(),
                context: glib::MainContext::ref_thread_default(),
            }),
        }
    }

    /// The connection the application's names are held on. A `NON_UNIQUE` application
    /// has none of its own, and then it is the one a proxy registers on.
    fn bus(&self) -> Result<gio::DBusConnection, ClaimError> {
        match self.app.dbus_connection() {
            Some(bus) => Ok(bus),
            None => gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
                .inspect(|_bus| {
                    #[cfg(windows)]
                    self.outlive(_bus);
                })
                .map_err(|e| ClaimError::Unavailable(e.to_string())),
        }
    }

    /// Go on when `bus` ends, where GLib would end the process with its unsaved text (TDD
    /// 33.19a), and say so to launches of the session this copy then is. Nobody else has seen
    /// to a connection the application did not register on.
    #[cfg(windows)]
    fn outlive(&self, bus: &gio::DBusConnection) {
        bus.set_exit_on_close(false);
        let base = self.base.clone();
        // Once more for each claim that asks for it, which says the same thing again.
        bus.connect_closed(move |_, _, error| {
            log::warn!("the session bus has ended ({error:?}): no launch reaches this copy now");
            crate::platform::win32::mark_off_the_bus(&app_id_for(&base, crate::current()));
        });
    }

    /// Take the ID of the session `name` beside the one held. Changes nothing when it
    /// fails.
    pub fn claim(&mut self, name: Option<&SessionName>) -> Result<Claim<'_>, ClaimError> {
        let id = app_id_for(&self.base, name);
        let taken = if id == self.held.id {
            None
        } else {
            Some(self.take(id)?)
        };
        Ok(Claim {
            #[cfg(windows)]
            published: taken
                .as_ref()
                .map(|taken| crate::platform::win32::publish(&taken.id)),
            identity: self,
            taken,
        })
    }

    fn take(&self, id: String) -> Result<Named, ClaimError> {
        let bus = self.bus()?;
        let proxy = if id == self.own && self.app.dbus_object_path().is_some() {
            request_name(&bus, &id)?;
            None
        } else if let Some(proxy) = self.retired.holding(&id) {
            request_name(&bus, &id)?;
            Some(proxy)
        } else {
            let handler = Rc::clone(&self.handler);
            Some(Proxy::register_as(&bus, &id, &self.actions, handler)?)
        };
        Ok(Named { id, proxy })
    }

    /// Give up `named`'s ID (the module's header).
    fn let_go(&self, named: Named) {
        if named.id.is_empty() {
            return;
        }
        if let Ok(bus) = self.bus() {
            release_name(&bus, &named.id);
        }
        if let Some(proxy) = named.proxy {
            self.retired.add(proxy);
        }
    }
}

impl Claim<'_> {
    /// Answer to the claimed ID only.
    pub fn commit(mut self) {
        let Some(taken) = self.taken.take() else {
            return;
        };
        #[cfg(windows)]
        if let Some(published) = self.published.take() {
            crate::platform::win32::keep(published);
        }
        let before = std::mem::replace(&mut self.identity.held, taken);
        self.identity.let_go(before);
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        // Before the name: a pid published for one that nobody owns is a copy that lost the bus.
        #[cfg(windows)]
        drop(self.published.take());
        if let Some(taken) = self.taken.take() {
            self.identity.let_go(taken);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proxy() -> Proxy {
        glib::Object::builder()
            .property("application-id", "org.example.sessions.retired")
            .build()
    }

    fn turn(context: &glib::MainContext) {
        while context.iteration(false) {}
    }

    /// A proxy given up is dropped from the main loop, and not while it delivers. Mutation:
    /// a `sweep` that keeps all or drops all.
    #[test]
    fn a_proxy_given_up_is_dropped_once_nothing_uses_it() {
        let context = glib::MainContext::new();
        let retired = Rc::new(Retired {
            proxies: RefCell::default(),
            context: context.clone(),
        });
        context
            .with_thread_default(|| {
                let given_up = proxy();
                let dropped = given_up.downgrade();
                given_up.imp().delivering.set(1);
                retired.add(given_up);
                turn(&context);
                let delivering = dropped.upgrade().expect("kept while delivering");
                delivering.imp().after_emit(&true.to_variant());
                drop(delivering);
                turn(&context);
                assert!(dropped.upgrade().is_none(), "dropped after");
            })
            .expect("the context is this thread's");
    }
}
