use std::sync::{Arc, Mutex};

use alex::{
    eval::HYBRID,
    position::{Position, Repetition, INITIAL},
    search::search,
    types::{move_to_mfen, Move, Side, Value},
};
use axum::{
    extract::{rejection::JsonRejection, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};

type Shared = Arc<Mutex<Game>>;
type Error = (StatusCode, &'static str);
type Reply = Result<Json<Snapshot>, Error>;

pub struct Game {
    position: Position,
    startpos: String,
    moves: Vec<(Move, Side)>,
    evaluations: Vec<Evaluation>,
    current: usize,
    revision: u64,
}

// Index zero is the starting position. Both scores favor Black when positive.
#[derive(Clone, Serialize, Debug, PartialEq)]
struct Evaluation {
    static_value: Value,
    search_value: Option<Value>,
}

fn black_score(side: Side, value: Value) -> Value {
    if side == Side::Black {
        value
    } else {
        -value
    }
}

impl Evaluation {
    fn new(position: &Position) -> Self {
        Self {
            static_value: black_score(position.side, HYBRID.evaluate(position)),
            search_value: None,
        }
    }
}

impl Default for Game {
    fn default() -> Self {
        Self::new(INITIAL.into(), INITIAL.parse().unwrap(), 0)
    }
}

impl Game {
    fn new(startpos: String, position: Position, revision: u64) -> Self {
        Self {
            evaluations: vec![Evaluation::new(&position)],
            position,
            startpos,
            moves: vec![],
            current: 0,
            revision,
        }
    }
}

#[derive(Serialize)]
pub struct Snapshot {
    mfen: String,
    startpos: String,
    moves: Vec<String>,
    evaluations: Vec<Evaluation>,
    current: usize,
    revision: u64,
    legal: Vec<String>,
    check: bool,
    repetition: Option<&'static str>,
}

impl Game {
    fn check_revision(&self, expected: Option<u64>) -> Result<(), Error> {
        if expected.is_some_and(|r| r != self.revision) {
            return Err((
                StatusCode::CONFLICT,
                "局面が変更されました。最新の棋譜を確認してください。",
            ));
        }
        Ok(())
    }

    fn legal(&self) -> Vec<(String, Move)> {
        let p = &self.position;
        if p.repetition().is_some() {
            return Vec::new();
        }
        p.playable_moves()
            .into_iter()
            .map(|mv| (move_to_mfen(mv, p.side), mv))
            .collect()
    }

    fn snapshot(&self) -> Json<Snapshot> {
        Json(Snapshot {
            mfen: self.position.to_string(),
            startpos: self.startpos.clone(),
            evaluations: self.evaluations.clone(),
            moves: self
                .moves
                .iter()
                .map(|&(mv, side)| move_to_mfen(mv, side))
                .collect(),
            current: self.current,
            revision: self.revision,
            legal: self.legal().into_iter().map(|(name, _)| name).collect(),
            check: self.position.checkers() != 0,
            repetition: self.position.repetition().map(|result| match result {
                Repetition::Draw => "千日手で引き分け",
                Repetition::PerpetualCheck { loser: Side::Black } => "連続王手の千日手で先手の負け",
                Repetition::PerpetualCheck { loser: Side::White } => "連続王手の千日手で後手の負け",
            }),
        })
    }

    fn play(&mut self, name: &str) -> Reply {
        self.append(name)?;
        self.revision += 1;
        Ok(self.snapshot())
    }

    fn append(&mut self, name: &str) -> Result<(), Error> {
        let (_, mv) = self
            .legal()
            .into_iter()
            .find(|(s, _)| s == name)
            .ok_or((StatusCode::BAD_REQUEST, "この局面では指せない手です。"))?;
        self.moves.truncate(self.current);
        self.moves.push((mv, self.position.side));
        self.position.do_move(mv, None);
        self.current += 1;
        self.evaluations.truncate(self.current);
        self.evaluations.push(Evaluation::new(&self.position));
        Ok(())
    }

    fn seek(&mut self, target: usize) -> Reply {
        if target > self.moves.len() {
            return Err((
                StatusCode::BAD_REQUEST,
                "指定された手数は棋譜にありません。",
            ));
        }
        while self.current < target {
            self.position.do_move(self.moves[self.current].0, None);
            self.current += 1;
        }
        while self.current > target {
            self.current -= 1;
            self.position.undo_move(self.moves[self.current].0);
        }
        self.revision += 1;
        Ok(self.snapshot())
    }
}

pub async fn get_game(State(state): State<Shared>) -> Json<Snapshot> {
    state.lock().unwrap().snapshot()
}

#[derive(Deserialize)]
pub struct Import {
    revision: u64,
    record: Record,
}

#[derive(Deserialize)]
struct Record {
    startpos: String,
    moves: Vec<String>,
    search_values: Option<Vec<Option<Value>>>,
}

impl Record {
    fn replay(self) -> Result<Game, Error> {
        let mut game = Game::from_start(self.startpos, 0)?;
        for name in self.moves {
            game.append(&name)?;
        }
        if let Some(scores) = self.search_values {
            if scores.len() != game.evaluations.len() {
                return Err((StatusCode::BAD_REQUEST, "評価値の数が棋譜と一致しません。"));
            }
            for (evaluation, saved) in game.evaluations.iter_mut().zip(scores) {
                evaluation.search_value = saved;
            }
        }
        Ok(game)
    }
}

pub async fn post_game(
    State(state): State<Shared>,
    body: Result<Json<Import>, JsonRejection>,
) -> Reply {
    let Json(Import { revision, record }) =
        body.map_err(|_| (StatusCode::BAD_REQUEST, "棋譜ファイルの形式が不正です。"))?;
    state.lock().unwrap().check_revision(Some(revision))?;
    let mut next = tokio::task::spawn_blocking(move || record.replay())
        .await
        .map_err(|_| (StatusCode::BAD_REQUEST, "棋譜を再現できませんでした。"))??;
    let mut game = state.lock().unwrap();
    game.check_revision(Some(revision))?;
    next.revision = revision + 1;
    *game = next;
    Ok(game.snapshot())
}

pub async fn get_board(State(state): State<Shared>) -> String {
    state.lock().unwrap().position.to_string()
}

#[derive(Deserialize)]
pub struct Setup {
    mfen: Option<String>,
    revision: Option<u64>,
}

pub async fn post_board(State(state): State<Shared>, Json(setup): Json<Setup>) -> Reply {
    let mut game = state.lock().unwrap();
    game.check_revision(setup.revision)?;
    let startpos = setup.mfen.unwrap_or_else(|| INITIAL.to_owned());
    *game = Game::from_start(startpos, game.revision + 1)?;
    Ok(game.snapshot())
}

impl Game {
    fn from_start(startpos: String, revision: u64) -> Result<Self, Error> {
        let position = startpos
            .parse::<Position>()
            .map_err(|_| (StatusCode::BAD_REQUEST, "局面が不正です。"))?;
        if position.is_attacked(position.crown_sq(!position.side), !position.side) {
            return Err((StatusCode::BAD_REQUEST, "相手の王に王手がかかっています。"));
        }
        Ok(Game::new(startpos, position, revision))
    }
}

#[derive(Deserialize)]
pub struct Play {
    mfen: String,
    revision: Option<u64>,
}

pub async fn post_move(State(state): State<Shared>, Json(m): Json<Play>) -> Reply {
    let mut game = state.lock().unwrap();
    game.check_revision(m.revision)?;
    game.play(&m.mfen)
}

#[derive(Deserialize)]
pub struct Current {
    current: usize,
    revision: Option<u64>,
}

pub async fn post_current(State(state): State<Shared>, Json(c): Json<Current>) -> Reply {
    let mut game = state.lock().unwrap();
    game.check_revision(c.revision)?;
    game.seek(c.current)
}

#[derive(Deserialize)]
pub struct Go {
    time: f64,
    revision: Option<u64>,
    mfen: Option<String>,
}

#[derive(Serialize)]
pub struct Bestmove {
    rates: alex::search::SearchRates,
    stats: alex::search::SearchStats,
    iterations: Vec<alex::search::Iteration>,
    mfen: String,
    depth: usize,
    seldepth: usize,
    nodes: u64,
    nps: u64,
    elapsed_ms: u64,
    hashfull: usize,
    value: Value,
    root_moves: Vec<(String, Value)>,
    pv: Vec<String>,
}

pub async fn post_bestmove(
    State(state): State<Shared>,
    Json(go): Json<Go>,
) -> Result<Json<Bestmove>, Error> {
    if !(0.1..=100.0).contains(&go.time) {
        return Err((
            StatusCode::BAD_REQUEST,
            "考慮時間は 0.1〜100 秒で指定してください。",
        ));
    }
    let record_search = go.mfen.is_none();
    let (mut position, revision) = {
        let game = state.lock().unwrap();
        game.check_revision(go.revision)?;
        let position = match go.mfen {
            Some(s) => s
                .parse()
                .map_err(|_| (StatusCode::BAD_REQUEST, "局面が不正です。"))?,
            None => game.position.clone(),
        };
        (position, game.revision)
    };
    if position.repetition().is_some() {
        return Err((StatusCode::BAD_REQUEST, "千日手で終局しています。"));
    }
    let side = position.side;
    let info = tokio::task::spawn_blocking(move || search(&mut position, go.time))
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "探索に失敗しました。"))?;
    {
        let mut game = state.lock().unwrap();
        game.check_revision(Some(revision))?;
        if let (true, Some(result)) = (record_search, &info) {
            let current = game.current;
            game.evaluations[current].search_value = Some(black_score(side, result.value));
        }
    }
    let mut best = Bestmove {
        rates: Default::default(),
        stats: Default::default(),
        iterations: vec![],
        mfen: "resign".into(),
        depth: 0,
        seldepth: 0,
        nodes: 0,
        nps: 0,
        elapsed_ms: 0,
        hashfull: 0,
        value: 0,
        root_moves: vec![],
        pv: vec![],
    };
    if let Some(info) = info {
        best.mfen = move_to_mfen(info.mv, side);
        best.rates = info.rates();
        best.stats = info.stats;
        best.iterations = info.iterations;
        best.depth = info.depth;
        best.seldepth = info.seldepth;
        best.nodes = info.nodes;
        best.nps = info.nps;
        best.elapsed_ms = info.elapsed.as_millis() as u64;
        best.hashfull = info.hashfull;
        best.value = info.value;
        for (mv, value, line) in info.root_moves {
            best.root_moves.push((move_to_mfen(mv, side), value));
            if mv == info.mv {
                let mut turn = !side;
                for reply in line {
                    best.pv.push(move_to_mfen(reply, turn));
                    turn = !turn;
                }
            }
        }
    }
    Ok(Json(best))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repetition_stops_play_until_the_record_is_rewound() {
        let mut game = Game::default();
        for _ in 0..2 {
            for mv in ["B1A3", "B8A6", "A3B1", "A6B8"] {
                assert!(game.snapshot().repetition.is_none());
                let _ = game.play(mv).unwrap();
            }
        }
        let end = game.snapshot();
        assert_eq!(end.repetition, Some("千日手で引き分け"));
        assert!(end.legal.is_empty());
        assert!(game.play("B1A3").is_err());
        assert!(game.seek(7).unwrap().repetition.is_none());
        assert_eq!(game.seek(8).unwrap().repetition, end.repetition);
        let _ = game.seek(7).unwrap();
        assert!(game.play("G7G6").unwrap().repetition.is_none());
    }

    #[test]
    fn new_game_archers_can_shoot_twice_without_reloading() {
        let mut game = Game::default();
        assert_eq!(
            game.position.to_string(),
            "cngkpgnc/llhhhhll/8/8/8/8/LLHHHHLL/CNGPKGNC b - 0 0"
        );
        for mv in [
            "A2A3", "A7A6", "A1A2S", "A8A7S", "B2B3", "B7B6", "A1B2S", "A8B7S",
        ] {
            game.append(mv).unwrap();
        }
        assert_eq!(
            game.position.to_string(),
            "angkpgnc/rrhhhhll/ll6/8/8/LL6/RRHHHHLL/ANGPKGNC b - 0 0"
        );
    }

    #[test]
    fn seek_and_replace_continuation() {
        let mut game = Game::default();
        let first = game.play("B1A3").unwrap();
        let second = game.play("G7G6").unwrap();
        assert_eq!(game.seek(0).unwrap().mfen, INITIAL);
        assert_eq!(game.seek(2).unwrap().mfen, second.mfen);
        let restored = game.seek(1).unwrap();
        assert_eq!(restored.mfen, first.mfen);
        assert_eq!(restored.moves, second.moves);
        assert_eq!(game.play("A7A6").unwrap().moves, ["B1A3", "A7A6"]);
        assert_eq!(game.seek(0).unwrap().mfen, INITIAL);
    }

    #[test]
    fn invalid_action_preserves_future() {
        let mut game = Game::default();
        let first = game.play("B1A3").unwrap();
        let before = game.seek(0).unwrap();
        assert!(game.play("A1A1").is_err());
        assert!(game.play("A7A6").is_err());
        assert!(game.seek(2).is_err());
        assert_eq!(
            game.check_revision(Some(first.revision)).unwrap_err().0,
            StatusCode::CONFLICT
        );
        let after = game.snapshot();
        assert_eq!(after.moves, before.moves);
        assert_eq!(after.revision, before.revision);
        assert_eq!(after.current, 0);
        assert_eq!(after.mfen, INITIAL);
    }

    #[test]
    fn combined_transfer_is_one_record_even_when_the_recipient_is_attacked() {
        let start = "k2b4/8/8/8/8/8/4G3/3PK3 b - 0 0";
        let mut game = Game::new(start.into(), start.parse().unwrap(), 0);
        assert!(game.play("D").is_err());
        assert!(game.play("E2F2D").is_err());
        let snapshot = game.snapshot();
        assert!(snapshot.legal.contains(&"E2D2".to_string()));
        assert!(snapshot.legal.contains(&"E2D2D".to_string()));
        let after = game.play("E2D2D").unwrap();
        assert_eq!(after.moves, ["E2D2D"]);
        assert_eq!(after.mfen, "k2b4/8/8/8/8/8/3G4/3PK3 w - 1 0");
        assert_eq!(game.seek(0).unwrap().mfen, start);
        assert_eq!(game.seek(1).unwrap().mfen, after.mfen);
    }

    #[test]
    fn standalone_demise_keeps_side_and_can_be_undone() {
        let mut game = Game::default();
        let first = game.play("D").unwrap();
        assert_eq!(first.moves, ["D"]);
        assert!(first.mfen.ends_with(" b - 1 0"));
        let second = game.play("A2A3").unwrap();
        assert_eq!(game.seek(0).unwrap().mfen, INITIAL);
        assert_eq!(game.seek(2).unwrap().mfen, second.mfen);
        assert_eq!(game.seek(1).unwrap().mfen, first.mfen);
        assert_eq!(game.position.states.len(), 2);
    }

    #[test]
    fn evaluations_follow_positions_across_transfers_and_branches() {
        let mut game = Game::default();
        let start = game.snapshot();
        assert_eq!(start.evaluations.len(), 1);
        let transfer = game.play("D").unwrap();
        assert_eq!(
            transfer.evaluations[1].static_value,
            HYBRID.evaluate(&game.position)
        );
        let first = game.play("B1A3").unwrap();
        assert_eq!(
            first.evaluations[2].static_value,
            -HYBRID.evaluate(&game.position)
        );
        let line = game.play("G7G6").unwrap();
        assert_eq!(game.seek(1).unwrap().evaluations, line.evaluations);
        let branch = game.play("A2A3").unwrap();
        assert_eq!(branch.evaluations.len(), 3);
        assert_eq!(&branch.evaluations[..2], &transfer.evaluations);
        assert_eq!(
            branch.evaluations[2].static_value,
            -HYBRID.evaluate(&game.position)
        );
    }

    #[tokio::test]
    async fn only_searches_of_the_recorded_position_update_the_graph() {
        let state = Arc::new(Mutex::new(Game::default()));
        let first = state.lock().unwrap().play("B1A3").unwrap();
        let analyze = |mfen| {
            post_bestmove(
                State(state.clone()),
                Json(Go {
                    time: 0.3,
                    revision: Some(first.revision),
                    mfen,
                }),
            )
        };
        let _ = analyze(Some(INITIAL.into())).await.unwrap();
        assert_eq!(state.lock().unwrap().evaluations, first.evaluations);
        let result = analyze(None).await.unwrap();
        let mut game = state.lock().unwrap();
        assert!(result.depth > 0);
        assert_eq!(result.iterations.len(), result.depth);
        assert!(result.stats.qnodes > 0);
        assert_eq!(
            result.rates.quiescence_share,
            Some(result.stats.qnodes as f64 / result.nodes as f64)
        );
        assert_eq!(game.revision, first.revision);
        assert_eq!(
            game.seek(0).unwrap().evaluations[1].search_value,
            Some(-result.value)
        );
        let branch = game.play("A2A3").unwrap();
        assert_eq!(branch.evaluations[1].search_value, None);
    }

    #[tokio::test]
    async fn analysis_does_not_change_the_record() {
        let state = Arc::new(Mutex::new(Game::default()));
        let go = Go {
            time: 1.0,
            revision: Some(0),
            mfen: None,
        };
        let result = post_bestmove(State(state.clone()), Json(go)).await.unwrap();
        let mut game = state.lock().unwrap();
        assert_eq!(game.position.to_string(), INITIAL);
        assert_eq!(game.revision, 0);
        assert!(game.moves.is_empty());
        assert!(result.depth > 0);
        assert!(result.seldepth >= result.depth);
        assert!(result.nodes > 0 && result.nps > 0);
        assert!(result.elapsed_ms > 0 && result.hashfull <= 1000);
        assert!(game.play(&result.mfen).is_ok());
        for mv in &result.pv {
            assert!(game.play(mv).is_ok(), "invalid PV move {mv}");
        }
    }

    #[tokio::test]
    async fn special_moves_and_reset() {
        let state = Arc::new(Mutex::new(Game::default()));
        let setup = "3k4/8/8/8/8/8/8/B3K3 b AR2l 0 0";
        let initial = post_board(
            State(state.clone()),
            Json(Setup {
                mfen: Some(setup.into()),
                revision: None,
            }),
        )
        .await
        .unwrap();
        assert!(initial.legal.iter().any(|s| s == "A1A2S"));
        assert!(initial.legal.iter().any(|s| s == "A1A2"));
        assert!(initial.legal.iter().any(|s| s == "F3C"));
        {
            let mut game = state.lock().unwrap();
            for mv in ["A1A2S", "F3C", "A1R"] {
                let played = game.play(mv).unwrap();
                assert_eq!(game.seek(0).unwrap().mfen, initial.mfen);
                assert_eq!(game.seek(1).unwrap().mfen, played.mfen);
                assert_eq!(game.seek(0).unwrap().mfen, initial.mfen);
            }
        }
        let reset = post_board(
            State(state.clone()),
            Json(Setup {
                mfen: None,
                revision: None,
            }),
        )
        .await
        .unwrap();
        assert!(reset.moves.is_empty());
        assert_eq!(reset.evaluations, Game::default().evaluations);
        assert_eq!(reset.current, 0);
        assert_eq!(reset.mfen, INITIAL);
        assert_eq!(get_game(State(state)).await.revision, reset.revision);
    }

    #[tokio::test]
    async fn import_opens_final_position_and_restores_search_scores() {
        let mut source = Game::default();
        let transfer = source.play("D").unwrap();
        let end = source.play("B1A3").unwrap();
        let record = Record {
            startpos: end.startpos.clone(),
            moves: end.moves.clone(),
            search_values: Some(vec![None, Some(123), None]),
        };
        let state = Arc::new(Mutex::new(Game::default()));
        let restored = post_game(
            State(state.clone()),
            Ok(Json(Import {
                record,
                revision: 0,
            })),
        )
        .await
        .unwrap();
        assert_eq!(restored.revision, 1);
        assert_eq!(restored.current, 2);
        assert_eq!(restored.mfen, end.mfen);
        assert_eq!(restored.moves, end.moves);
        assert_eq!(restored.evaluations[1].search_value, Some(123));
        assert_eq!(
            restored.evaluations[1].static_value,
            transfer.evaluations[1].static_value
        );
        assert_eq!(state.lock().unwrap().seek(1).unwrap().mfen, transfer.mfen);
    }

    #[tokio::test]
    async fn invalid_or_stale_import_preserves_the_entire_record() {
        let state = Arc::new(Mutex::new(Game::default()));
        let before = state.lock().unwrap().play("A2A3").unwrap();
        let import = |revision, search_values, reply: &str| {
            let record = Record {
                startpos: INITIAL.into(),
                moves: vec!["B1A3".into(), reply.into()],
                search_values,
            };
            post_game(State(state.clone()), Ok(Json(Import { revision, record })))
        };
        assert_eq!(
            import(0, None, "G7G6").await.err().unwrap().0,
            StatusCode::CONFLICT
        );
        assert!(import(1, None, "A1A1").await.is_err());
        assert!(import(1, Some(vec![]), "G7G6").await.is_err());
        let after = get_game(State(state)).await;
        assert_eq!(after.revision, before.revision);
        assert_eq!(after.moves, before.moves);
        assert_eq!(after.current, before.current);
        assert_eq!(after.evaluations, before.evaluations);
        assert_eq!(after.mfen, before.mfen);
    }
}
