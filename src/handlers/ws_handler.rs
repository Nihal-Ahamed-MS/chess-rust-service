use futures::{SinkExt, StreamExt};
use shakmaty::{Chess, Position, fen::Fen};
use sqlx::Connection;
use std::sync::Arc;
use tokio::sync::mpsc;
use uuid::Uuid;

use axum::{
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    response::IntoResponse,
};

use crate::{
    models::game_model::{Game, Move, Player},
    state::AppState,
    types::game_types::{ClientGameMessage, GameStatus, ServerGameMessage},
};

pub fn join_queue(state: Arc<AppState>, player: Player) -> Option<Game> {
    let mut queue = state.queue.lock().unwrap();

    queue.push_back(player);

    if queue.len() >= 2 {
        let p1 = queue.pop_front().unwrap();
        let p2 = queue.pop_front().unwrap();

        let game = Game {
            id: Uuid::new_v4(),
            white: p1.id,
            black: p2.id,
            game_status: GameStatus::OnGoing,
            result: None,
            moves: None,
            fen: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".to_string(),
        };

        let mut games = state.games.lock().unwrap();
        games.insert(game.id, game.clone());

        Some(game)
    } else {
        None
    }
}

async fn handle_socket(socket: WebSocket, state: Arc<AppState>) {
    let (mut ws_sender, mut ws_receiver) = socket.split();

    let (tx, mut rx) = mpsc::unbounded_channel::<String>();

    // Forward channel → websocket
    tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            ws_sender.send(Message::Text(msg.into())).await.unwrap();
        }
    });

    let mut player: Option<Player> = None;

    while let Some(Ok(msg)) = ws_receiver.next().await {
        if let Message::Text(text) = msg {
            let parsed = serde_json::from_str(&text).unwrap();

            match parsed {
                ClientGameMessage::Init { player_id } => {
                    player = Some(Player { id: player_id });

                    // store connection
                    state
                        .connections
                        .lock()
                        .unwrap()
                        .insert(player_id, tx.clone());

                    let response = serde_json::to_string(&ServerGameMessage::Connected).unwrap();
                    tx.send(response).unwrap();
                }

                ClientGameMessage::JoinQueue => {
                    if let Some(p) = player.clone() {
                        if let Some(game) = join_queue(state.clone(), p) {
                            let connections = state.connections.lock().unwrap();

                            let msg = serde_json::to_string(&ServerGameMessage::Matched {
                                game_id: game.id.to_string(),
                            })
                            .unwrap();

                            // notify both players
                            if let Some(tx1) = connections.get(&game.white) {
                                tx1.send(msg.clone()).unwrap();
                            }
                            if let Some(tx2) = connections.get(&game.black) {
                                tx2.send(msg.clone()).unwrap();
                            }
                        } else {
                            let msg = serde_json::to_string(&ServerGameMessage::Waiting).unwrap();
                            tx.send(msg).unwrap();
                        }
                    } else {
                        let error = serde_json::to_string(&"Error: INITialize first").unwrap();
                        tx.send(error).unwrap();
                    }
                }

                ClientGameMessage::Move {
                    game_id,
                    player_id,
                    from,
                    to,
                } => {
                    let connections = state.connections.lock().unwrap();
                    let mut games = state.games.lock().unwrap();
                    let new_move = Move {
                        from: from.clone(),
                        to: to.clone(),
                    };

                    if let Some(game) = games.get_mut(&game_id) {
                        let current_fen = game.fen.clone();
                        let fen_wrapper: Fen = match current_fen.parse() {
                            Ok(f) => f,
                            Err(_) => {
                                eprintln!("Invalid FEN syntax");
                                return;
                            }
                        };

                        let mut pos: Chess =
                            match fen_wrapper.into_position(shakmaty::CastlingMode::Standard) {
                                Ok(p) => p,
                                Err(_) => {
                                    eprintln!("Illegal FEN position");
                                    return;
                                }
                            };
                        let is_white_turn = pos.turn().is_white();

                        if ((is_white_turn && game.white != player_id)
                            || (!is_white_turn && game.black != player_id))
                        {
                            return;
                        };

                        let uci_move = format!("{}{}", from, to);
                        let maybe_move = uci_move
                            .parse::<shakmaty::uci::UciMove>()
                            .ok()
                            .and_then(|uci| uci.to_move(&pos).ok());

                        match maybe_move {
                            Some(m) if pos.is_legal(m) => {
                                pos.play_unchecked(m);
                                game.fen = Fen::from_position(&pos, shakmaty::EnPassantMode::Legal)
                                    .to_string();

                                if let Some(moves_json) = &mut game.moves {
                                    moves_json.push(new_move.clone())
                                } else {
                                    game.moves = Some(sqlx::types::Json(vec![new_move.clone()]))
                                }

                                let opp_id = games.get(&game_id).map(|g| {
                                    if g.white == player_id {
                                        g.black
                                    } else {
                                        g.white
                                    }
                                });

                                if let Some(target_player) = opp_id {
                                    if let Some(tx) = connections.get(&target_player) {
                                        let msg = serde_json::to_string(&new_move).unwrap();
                                        tx.send(msg).unwrap();
                                    }
                                }
                            }
                            _ => {
                                eprintln!("Illegal move attempted: {} to {}", from, to);
                            }
                        }
                    } else {
                        // communicate
                    }
                }
            }
        }
    }
}

pub async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}
