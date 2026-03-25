use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(tag = "type")]
pub enum ClientGameMessage {
    Init {
        player_id: Uuid,
    },
    JoinQueue,
    Move {
        game_id: Uuid,
        player_id: Uuid,
        from: String,
        to: String,
    },
    // ENDED,
    // ABORTED,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum GameStatus {
    OnGoing,
    Ended,
    Aborted,
}

#[derive(Serialize)]
#[serde(tag = "type")]
pub enum ServerGameMessage {
    Connected,
    Waiting,
    Matched { game_id: String },
    Ended,
}

pub type PlayerId = Uuid;
pub type GameId = Uuid;
pub type White = String;
pub type Black = String;
