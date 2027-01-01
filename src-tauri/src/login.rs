//! Keeps the desktop player in step with the list of folders, now and after each restart.

use crate::player;
use crate::store::Store;
use crate::system;

pub fn follow(store: &Store) -> Result<(), String> {
    let moving = store.list.folders.iter().any(|e| e.moves()) && player::can_move();
    system::start_at_login(moving && store.list.at_login && system::settled())
        .map_err(|e| format!("Starting at login couldn't be changed: {e}"))?;
    if player::running() {
        player::nudge();
    } else if moving {
        system::start_player().map_err(|e| format!("The animation couldn't be started: {e}"))?;
    }
    Ok(())
}
