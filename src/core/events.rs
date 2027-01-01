// SPDX-License-Identifier: MPL-2.0
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

struct SignalState<F: ?Sized> {
    next_id: u64,
    slots: BTreeMap<u64, Rc<SignalSlot<F>>>,
}

pub(crate) struct SignalSlot<F: ?Sized> {
    connected: Rc<Cell<bool>>,
    pub(crate) callback: RefCell<Box<F>>,
}

impl<F: ?Sized> SignalSlot<F> {
    pub(crate) fn is_connected(&self) -> bool {
        self.connected.get()
    }
}

pub(crate) struct SignalCore<F: ?Sized + 'static> {
    state: Rc<RefCell<SignalState<F>>>,
}

impl<F: ?Sized + 'static> Clone for SignalCore<F> {
    fn clone(&self) -> Self {
        Self {
            state: Rc::clone(&self.state),
        }
    }
}

impl<F: ?Sized + 'static> Default for SignalCore<F> {
    fn default() -> Self {
        Self {
            state: Rc::new(RefCell::new(SignalState {
                next_id: 0,
                slots: BTreeMap::new(),
            })),
        }
    }
}

impl<F: ?Sized + 'static> SignalCore<F> {
    pub(crate) fn connect(&self, callback: Box<F>) -> Connection {
        let (id, slot) = {
            let mut state = self.state.borrow_mut();
            let mut id = state.next_id;
            while state.slots.contains_key(&id) {
                id = id.wrapping_add(1);
            }
            state.next_id = id.wrapping_add(1);

            let slot = Rc::new(SignalSlot {
                connected: Rc::new(Cell::new(true)),
                callback: RefCell::new(callback),
            });
            state.slots.insert(id, Rc::clone(&slot));
            (id, slot)
        };

        let weak_state = Rc::downgrade(&self.state);
        let active = Rc::clone(&slot.connected);
        let disconnect = Rc::new(move || {
            if active.replace(false)
                && let Some(state) = weak_state.upgrade()
            {
                state.borrow_mut().slots.remove(&id);
            }
        });

        let weak_state = Rc::downgrade(&self.state);
        let active = Rc::clone(&slot.connected);
        let is_connected = Rc::new(move || {
            active.get()
                && weak_state
                    .upgrade()
                    .is_some_and(|state| state.borrow().slots.contains_key(&id))
        });

        Connection {
            disconnect,
            is_connected,
        }
    }

    pub(crate) fn slots(&self) -> Vec<Rc<SignalSlot<F>>> {
        self.state.borrow().slots.values().cloned().collect()
    }
}

/// A handle that can disconnect a signal callback. Dropping it leaves the
/// callback connected; call [`disconnect`](Self::disconnect) to remove it.
#[derive(Clone)]
pub struct Connection {
    disconnect: Rc<dyn Fn()>,
    is_connected: Rc<dyn Fn() -> bool>,
}

impl Connection {
    pub fn disconnect(&self) {
        (self.disconnect)();
    }

    pub fn is_connected(&self) -> bool {
        (self.is_connected)()
    }
}

/// Owns several signal connections and disconnects them together when dropped.
#[derive(Default)]
pub struct ConnectionGroup {
    connections: Vec<Connection>,
}

impl ConnectionGroup {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, connection: Connection) {
        self.connections.push(connection);
    }

    pub fn connect<T: 'static>(
        &mut self,
        signal: &Signal<T>,
        callback: impl FnMut(&T) + 'static,
    ) -> Connection {
        let connection = signal.connect(callback);
        self.add(connection.clone());
        connection
    }

    pub fn disconnect_all(&mut self) {
        for connection in self.connections.drain(..) {
            connection.disconnect();
        }
    }

    pub fn len(&self) -> usize {
        self.connections.len()
    }

    pub fn is_empty(&self) -> bool {
        self.connections.is_empty()
    }
}

impl Drop for ConnectionGroup {
    fn drop(&mut self) {
        self.disconnect_all();
    }
}

/// A synchronous signal whose callbacks are invoked in connection order.
pub struct Signal<T: 'static> {
    callbacks: SignalCore<dyn FnMut(&T)>,
}

impl<T: 'static> Clone for Signal<T> {
    fn clone(&self) -> Self {
        Self {
            callbacks: self.callbacks.clone(),
        }
    }
}

impl<T: 'static> Default for Signal<T> {
    fn default() -> Self {
        Self {
            callbacks: SignalCore::default(),
        }
    }
}

impl<T: 'static> Signal<T> {
    pub fn connect(&self, mut callback: impl FnMut(&T) + 'static) -> Connection {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(connections) =
            crate::core::components::script_runtime::current_script_connections()
        {
            let weak = Rc::downgrade(&connections);
            let connection = self.callbacks.connect(Box::new(move |event| {
                if let Some(connections) = weak.upgrade() {
                    crate::core::components::script_runtime::with_script_connections(
                        &connections,
                        || {
                            crate::core::components::script_runtime::run_script_lifecycle(
                                "signal callback",
                                || callback(event),
                            )
                        },
                    );
                }
            }));
            connections.borrow_mut().add(connection.clone());
            return connection;
        }

        self.callbacks.connect(Box::new(callback))
    }

    pub fn emit(&self, event: &T) {
        for slot in self.callbacks.slots() {
            if !slot.is_connected() {
                continue;
            }
            if let Ok(mut callback) = slot.callback.try_borrow_mut() {
                callback(event);
            } else {
                log::warn!("Signal callback attempted to recursively emit its own signal");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn signal_connections_can_be_disconnected() {
        let signal = Signal::<u32>::default();
        let calls = Rc::new(Cell::new(0));
        let calls_in_handler = Rc::clone(&calls);
        let connection = signal.connect(move |_| calls_in_handler.set(calls_in_handler.get() + 1));

        signal.emit(&1);
        assert_eq!(calls.get(), 1);
        assert!(connection.is_connected());

        connection.disconnect();
        assert!(!connection.is_connected());
        signal.emit(&2);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn connection_group_disconnects_connections_on_drop() {
        let signal = Signal::<u32>::default();
        let calls = Rc::new(Cell::new(0));
        {
            let mut connections = ConnectionGroup::new();
            let calls_in_handler = Rc::clone(&calls);
            connections.connect(&signal, move |_| {
                calls_in_handler.set(calls_in_handler.get() + 1)
            });
            assert_eq!(connections.len(), 1);
        }

        signal.emit(&1);
        assert_eq!(calls.get(), 0);
    }
}
