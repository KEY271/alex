use api::{get_board, post_bestmove, post_board, post_current, post_move, Game};
use axum::{
    http::{header::CONTENT_TYPE, HeaderValue},
    routing::{get, post},
    Router,
};
use std::{
    env,
    sync::{Arc, Mutex},
};

use tower_http::{cors::CorsLayer, services::ServeDir};

mod api;
mod notation;

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().collect();
    let mut app = Router::new()
        .route("/api/game", get(api::get_game).post(api::post_game))
        .route("/api/record", get(api::get_record))
        .route("/api/board", get(get_board))
        .route("/api/board", post(post_board))
        .route("/api/move", post(post_move))
        .route("/api/delete", post(api::post_delete))
        .route("/api/current", post(post_current))
        .route("/api/bestmove", post(post_bestmove))
        .route("/api/bestmove/stream", post(api::post_stream))
        .route("/api/bestmove/stop", post(api::post_stop));
    if !args.contains(&"--server-only".to_string()) {
        let static_dir = ServeDir::new("static");
        app = app.nest_service("/", static_dir);
    }
    let state = Arc::new(Mutex::new(Game::default()));
    let origins = ["http://127.0.0.1:5173".parse::<HeaderValue>().unwrap()];
    let app = app.with_state(state).layer(
        CorsLayer::new()
            .allow_origin(origins)
            .allow_headers([CONTENT_TYPE])
            .expose_headers([api::SEARCH_ID]),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:3001")
        .await
        .unwrap();

    println!("Server: http://127.0.0.1:3001");
    axum::serve(listener, app).await.unwrap();
}
