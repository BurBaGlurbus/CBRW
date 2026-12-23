//! Steam's word on who owns what (`ISteamInventory`). Like `SteamInventory.Update` `0xD997D0`
//! this asks one question after the other.

use super::super::outfit::{Choice, LONGEST_LIST, Look, Worn};
use super::super::packet::{PlayerId, short};
use super::super::wardrobe::Stack;
use bevy::log::{info, warn};
use std::collections::VecDeque;
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use steamworks::sys::{self, EResult, SteamInventoryResult_t};

/// How long Steam may think about one question.
pub(super) const PATIENCE: Duration = Duration::from_secs(20);
/// `SteamInventory.maxItems`.
const MOST_ITEMS: usize = 3000;
/// Nobody wears more than six. Whoever sends all that they own is read up to here.
const MOST_WORN: usize = 64;
/// The largest property that is taken from Steam.
const LONGEST_TAGS: u32 = 1024;

/// Steam is initialised as long as somebody has a [`Lists`], see [`Steam`](super::Steam).
pub(super) fn inventory() -> *mut sys::ISteamInventory {
    // SAFETY: see above.
    unsafe { sys::SteamAPI_SteamInventory_v003() }
}

/// What Steam has answered. It keeps the answer until nobody needs it any more.
pub(super) struct Answer(SteamInventoryResult_t);

impl Drop for Answer {
    fn drop(&mut self) {
        // SAFETY: the number comes from Steam and is not used again.
        unsafe { sys::SteamAPI_ISteamInventory_DestroyResult(inventory(), self.0) }
    }
}

impl Answer {
    /// Asks Steam for everything that belongs to this player. That only reads
    /// (`SteamInventory.TryLoadInventory` `0xD902E0`).
    pub(super) fn about_everything() -> Option<Self> {
        let mut number = sys::k_SteamInventoryResultInvalid;
        // SAFETY: Steam only writes the number.
        let is_asked =
            unsafe { sys::SteamAPI_ISteamInventory_GetAllItems(inventory(), &mut number) };
        is_asked.then(|| Self(number))
    }

    /// Asks Steam to read a list that somebody has sent around.
    pub(super) fn about(list: &[u8]) -> Option<Self> {
        let mut number = sys::k_SteamInventoryResultInvalid;
        // SAFETY: Steam copies the list during the call.
        let is_asked = unsafe {
            sys::SteamAPI_ISteamInventory_DeserializeResult(
                inventory(),
                &mut number,
                list.as_ptr().cast(),
                list.len() as u32,
                false,
            )
        };
        is_asked.then(|| Self(number))
    }

    pub(super) fn state(&self) -> EResult {
        // SAFETY: the number belongs to an answer that still exists.
        unsafe { sys::SteamAPI_ISteamInventory_GetResultStatus(inventory(), self.0) }
    }

    /// Whether all that it names belongs to this player.
    pub(super) fn is_about(&self, player: PlayerId) -> bool {
        // SAFETY: as above.
        unsafe { sys::SteamAPI_ISteamInventory_CheckResultSteamID(inventory(), self.0, player) }
    }

    /// The list for others to read (`SteamInventory.SerializeInventory` `0xD923A0`).
    fn signed(&self) -> Option<Vec<u8>> {
        let mut size = 0;
        // SAFETY: as above. Without a place for the list, Steam only tells how long it is.
        let is_known = unsafe {
            sys::SteamAPI_ISteamInventory_SerializeResult(
                inventory(),
                self.0,
                null_mut(),
                &mut size,
            )
        };
        if !is_known || size as usize > LONGEST_LIST {
            return None;
        }
        let mut list = vec![0_u8; size as usize];
        // SAFETY: Steam writes at most `size` bytes.
        let is_written = unsafe {
            sys::SteamAPI_ISteamInventory_SerializeResult(
                inventory(),
                self.0,
                list.as_mut_ptr().cast(),
                &mut size,
            )
        };
        list.truncate(size as usize);
        is_written.then_some(list)
    }

    /// The number of every item with its property "tags".
    pub(super) fn items(&self) -> Vec<(i32, String)> {
        let items = self.details().into_iter().take(MOST_WORN).zip(0..);
        let items = items.map(|(item, number)| (item.m_iDefinition, self.tags(number)));
        items.collect()
    }

    /// Everything that it names, with the numbers of the copies.
    pub(super) fn stacks(&self) -> Vec<Stack> {
        let stacks = self.details().into_iter().zip(0..);
        let stacks = stacks.map(|(item, number)| Stack {
            id: item.m_itemId,
            item: item.m_iDefinition,
            count: item.m_unQuantity.into(),
            tags: self.tags(number),
        });
        stacks.collect()
    }

    fn details(&self) -> Vec<sys::SteamItemDetails_t> {
        let mut count = 0;
        // SAFETY: as above. Without a place for the items, Steam only counts them.
        let is_known = unsafe {
            sys::SteamAPI_ISteamInventory_GetResultItems(
                inventory(),
                self.0,
                null_mut(),
                &mut count,
            )
        };
        if !is_known || count as usize > MOST_ITEMS {
            return Vec::new();
        }
        let nothing = sys::SteamItemDetails_t {
            m_itemId: 0,
            m_iDefinition: 0,
            m_unQuantity: 0,
            m_unFlags: 0,
        };
        let mut items = vec![nothing; count as usize];
        // SAFETY: Steam writes at most `count` items.
        let is_written = unsafe {
            sys::SteamAPI_ISteamInventory_GetResultItems(
                inventory(),
                self.0,
                items.as_mut_ptr(),
                &mut count,
            )
        };
        items.truncate(if is_written { count as usize } else { 0 });
        items
    }

    /// The property "tags" of an item (`SteamInventory.GetAttributes` `0xD93010`).
    fn tags(&self, item: u32) -> String {
        let mut size = LONGEST_TAGS;
        let mut text = vec![0_u8; size as usize];
        // SAFETY: as above, and Steam writes at most `size` bytes.
        let is_written = unsafe {
            sys::SteamAPI_ISteamInventory_GetResultItemProperty(
                inventory(),
                self.0,
                item,
                c"tags".as_ptr(),
                text.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if !is_written {
            return String::new();
        }
        let text = text.split(|&letter| letter == 0).next();
        String::from_utf8_lossy(text.unwrap_or_default()).into_owned()
    }
}

struct Question {
    /// Whose items the answer has to name.
    owner: PlayerId,
    /// This player's items were asked for by their numbers.
    is_own: bool,
    answer: Answer,
    since: Instant,
}

/// The items of the players in a lobby.
pub struct Lists {
    me: PlayerId,
    /// What this player wears, as soon as somebody has said it.
    choice: Option<Choice>,
    /// Steam has to be asked about it.
    is_own_wanted: bool,
    /// Lists that Steam has not seen yet, one for each player.
    unread: VecDeque<(PlayerId, Vec<u8>)>,
    asked: Option<Question>,
    /// What this player wears, signed.
    pub own: Vec<u8>,
    /// What has been read, or could not be, and has not been fetched.
    pub read: Vec<(PlayerId, Option<Vec<Worn>>)>,
}

impl Lists {
    pub fn new(me: PlayerId) -> Self {
        Self {
            me,
            choice: None,
            is_own_wanted: false,
            unread: VecDeque::new(),
            asked: None,
            own: Vec::new(),
            read: Vec::new(),
        }
    }

    /// This player comes into a lobby. An item may have been sold in the meantime.
    pub fn start_again(&mut self) {
        self.unread.clear();
        self.read.clear();
        self.is_own_wanted = true;
    }

    /// This player wears something else.
    pub fn wear(&mut self, choice: Choice) {
        if self.choice != Some(choice) {
            self.choice = Some(choice);
            self.is_own_wanted = true;
        }
    }

    /// Lets Steam read a list. Only the last one of every player counts.
    pub fn ask(&mut self, owner: PlayerId, list: Vec<u8>) {
        self.unread.retain(|(other, _)| *other != owner);
        self.unread.push_back((owner, list));
    }

    /// Runs once in every frame.
    pub fn update(&mut self) {
        if inventory().is_null() {
            return;
        }
        let Some(question) = &self.asked else {
            self.asked = self.next_question();
            return;
        };
        match question.answer.state() {
            EResult::k_EResultPending if question.since.elapsed() < PATIENCE => return,
            EResult::k_EResultOK | EResult::k_EResultExpired => {
                if let Some(question) = self.asked.take() {
                    self.take(&question);
                }
            }
            state => {
                let owner = question.owner;
                info!(
                    "Steam cannot say what player {} wears: {state:?}",
                    short(owner)
                );
                self.read.push((owner, None));
            }
        }
        self.asked = None;
    }

    fn next_question(&mut self) -> Option<Question> {
        let own = self.choice.filter(|_| self.is_own_wanted);
        let (owner, answer) = if let Some(Choice(items)) = own {
            self.is_own_wanted = false;
            let mut number = sys::k_SteamInventoryResultInvalid;
            // SAFETY: Steam copies the numbers during the call.
            let is_asked = unsafe {
                sys::SteamAPI_ISteamInventory_GetItemsByID(
                    inventory(),
                    &mut number,
                    items.as_ptr(),
                    items.len() as u32,
                )
            };
            (self.me, is_asked.then(|| Answer(number)))
        } else {
            let (owner, list) = self.unread.pop_front()?;
            (owner, Answer::about(&list))
        };
        let Some(answer) = answer else {
            info!(
                "Steam does not want to say what player {} wears",
                short(owner)
            );
            self.read.push((owner, None));
            return None;
        };
        Some(Question {
            owner,
            is_own: own.is_some(),
            answer,
            since: Instant::now(),
        })
    }

    /// `SteamInventory.DeserializeResult` `0xD8D1D0`.
    fn take(&mut self, question: &Question) {
        let (owner, answer) = (question.owner, &question.answer);
        if !answer.is_about(owner) {
            warn!(
                "The item list of player {} belongs to somebody else",
                short(owner)
            );
            return;
        }
        let items = answer.items().into_iter();
        let items = items.map(|(item, tags)| Worn {
            item,
            look: Look::read(&tags),
        });
        let items: Vec<Worn> = items.collect();
        let numbers: Vec<i32> = items.iter().map(|worn| worn.item).collect();
        info!("Player {} wears the items {numbers:?}", short(owner));
        if question.is_own {
            self.own = answer.signed().unwrap_or_default();
        }
        self.read.push((owner, Some(items)));
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    /// All that this program asks Steam about items. None of it changes anything.
    const READING: [&str; 9] = [
        "CheckResultSteamID",
        "DeserializeResult",
        "DestroyResult",
        "GetAllItems",
        "GetItemsByID",
        "GetResultItemProperty",
        "GetResultItems",
        "GetResultStatus",
        "SerializeResult",
    ];
    /// In two pieces, so that this file does not name anything itself.
    const START: &str = concat!("ISteam", "Inventory_");

    /// The names of all functions of that interface in the files of a folder.
    fn calls(folder: &Path) -> Vec<String> {
        let mut found = Vec::new();
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                found.extend(calls(&path));
                continue;
            }
            let text = String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned();
            found.extend(text.split(START).skip(1).map(|text| {
                let name = text.split(|letter: char| !letter.is_alphanumeric()).next();
                name.unwrap_or_default().to_owned()
            }));
        }
        found
    }

    /// Steam's interface could also open, swap, sell and use up what belongs to the player.
    #[test]
    fn nothing_changes_what_belongs_to_the_player() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("source");
        let calls = calls(&source);
        assert!(calls.len() >= READING.len());
        for name in calls {
            assert!(READING.contains(&&*name), "{name} may change something");
        }
    }
}
