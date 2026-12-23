//! The service that finds and opens lobbies: Steam, or the stand-in of [`demo`](super::demo).
//! It starts when the player opens online play, because Steam shows friends that they play
//! Crab Game from then on.

use super::record;
use bevy::{input::InputSystems, prelude::*};
use fps_controller::net::{
    lobby::{Lobbies, LobbyEvent},
    loot::Loot,
    outfit::Worn,
    packet::{Delivery, PlayerId},
    transport::{Connection, Incoming, Link},
};
use fps_controller::online::OnlineSystems;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The windows and the running game use the same service.
#[derive(Clone)]
pub struct Shared(Arc<Mutex<dyn Lobbies>>);

impl Shared {
    pub fn new(lobbies: impl Lobbies + 'static) -> Self {
        Self(Arc::new(Mutex::new(lobbies)))
    }

    pub fn lock(&self) -> MutexGuard<'_, dyn Lobbies + 'static> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Link for Shared {
    fn me(&self) -> PlayerId {
        self.lock().me()
    }

    fn members(&self) -> Vec<PlayerId> {
        self.lock().members()
    }

    fn departures(&self, player: PlayerId) -> u32 {
        self.lock().departures(player)
    }

    fn owner(&self) -> PlayerId {
        self.lock().owner()
    }

    fn name(&self, player: PlayerId) -> String {
        self.lock().name(player)
    }

    fn portrait(&self, player: PlayerId) -> Option<Vec<u8>> {
        self.lock().portrait(player)
    }

    fn lobby_data(&self, key: &str) -> Option<String> {
        self.lock().lobby_data(key)
    }

    fn set_lobby_data(&mut self, key: &str, value: &str) {
        self.lock().set_lobby_data(key, value);
    }

    fn member_limit(&self) -> Option<usize> {
        self.lock().member_limit()
    }

    fn send(&mut self, to: PlayerId, channel: u32, delivery: Delivery, message: &[u8]) {
        record::note(|record| record.sent(to, channel, message));
        self.lock().send(to, channel, delivery, message);
    }

    fn receive(&mut self) -> Vec<Incoming> {
        let incoming = self.lock().receive();
        record::note(|record| {
            incoming
                .iter()
                .try_for_each(|message| record.received(message))?;
            record.flush()
        });
        incoming
    }

    fn connection(&self, player: PlayerId) -> Connection {
        self.lock().connection(player)
    }

    fn accept(&mut self, player: PlayerId) {
        self.lock().accept(player);
    }

    fn close(&mut self, player: PlayerId) {
        self.lock().close(player);
    }

    fn own_outfit(&self) -> Vec<u8> {
        self.lock().own_outfit()
    }

    fn read_outfit(&mut self, owner: PlayerId, list: Vec<u8>) {
        self.lock().read_outfit(owner, list);
    }

    fn outfits(&mut self) -> Vec<(PlayerId, Option<Vec<Worn>>)> {
        self.lock().outfits()
    }

    fn read_crate(&mut self, owner: PlayerId, list: Vec<u8>) {
        self.lock().read_crate(owner, list);
    }

    fn crates(&mut self) -> Vec<(PlayerId, Vec<Loot>)> {
        self.lock().crates()
    }
}

#[derive(Resource, Default)]
pub struct Service(Option<Shared>);

/// What the service has reported.
#[derive(Message, Debug, Clone)]
pub struct ServiceNews(pub LobbyEvent);

impl Service {
    /// The running service, if it has been started.
    pub fn get(&self) -> Option<&Shared> {
        self.0.as_ref()
    }

    /// Starts the service unless it runs already. The error is for the player.
    pub fn connect(&mut self) -> Result<Shared, String> {
        if let Some(service) = &self.0 {
            return Ok(service.clone());
        }
        let service =
            start().inspect_err(|error| warn!("No Steam: {}", error.replace("\n\n", " ")))?;
        self.0 = Some(service.clone());
        Ok(service)
    }
}

fn start() -> Result<Shared, String> {
    if super::demo::is_wanted() {
        return Ok(Shared::new(super::demo::Demo::start()));
    }
    start_steam()
}

#[cfg(feature = "steam")]
fn start_steam() -> Result<Shared, String> {
    fps_controller::net::steam::Steam::start()
        .map(Shared::new)
        .map_err(|error| {
            format!(
                "Steam does not answer. Start Steam, sign in to an account that owns \
                 Crab Game, and try again.\n\n{error}"
            )
        })
}

#[cfg(not(feature = "steam"))]
fn start_steam() -> Result<Shared, String> {
    Err("This program was built without Steam.".into())
}

fn poll(service: Res<Service>, mut news: MessageWriter<ServiceNews>) {
    if let Some(service) = service.get() {
        let events = service.lock().poll();
        news.write_batch(events.into_iter().map(ServiceNews));
    }
}

pub fn install(app: &mut App) {
    app.init_resource::<Service>()
        .add_message::<ServiceNews>()
        .add_systems(
            PreUpdate,
            poll.after(InputSystems).before(OnlineSystems::Exchange),
        );
}
