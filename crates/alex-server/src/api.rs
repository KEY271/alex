use crate::notation::{self, Notation};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, Weak,
    },
};

use alex::{
    eval::HYBRID,
    position::{Position, Repetition, INITIAL},
    search::{search_with_progress, SearchInfo},
    types::{move_to_mfen, Move, Side, Value, MAX_PLY, MOVE_DEMISE},
};
use axum::{
    body::Body,
    extract::{rejection::JsonRejection, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

type Shared = Arc<Mutex<Game>>;
type Error = (StatusCode, &'static str);
type Reply = Result<Json<Snapshot>, Error>;

pub const SEARCH_ID: axum::http::HeaderName = axum::http::HeaderName::from_static("x-search-id");
static NEXT_SEARCH: AtomicU64 = AtomicU64::new(1);

struct RecordedMove {
    mv: Move,
    mfen: String,
    notation: Notation,
    evaluation: Evaluation,
}

// A line owns only the moves after it diverges from its parent.
#[derive(Default)]
struct Line {
    parent: usize,
    from: usize,
    moves: Vec<RecordedMove>,
}

#[derive(Serialize)]
struct Fork {
    selected: usize,
    choices: Vec<(usize, String)>,
}

#[derive(Serialize)]
struct Deletion {
    ply: usize,
    side: &'static str,
    count: usize,
}

pub struct Game {
    // Removing a token stops just that search. Replacing the game drops them all.
    searches: HashMap<u64, Arc<()>>,
    position: Position,
    startpos: String,
    initial: Evaluation,
    lines: Vec<Line>,
    // Owner of each move on the selected line, including its shared prefix.
    path: Vec<usize>,
    current: usize,
    revision: u64,
}

// All scores favor Black when positive.
#[derive(Clone, Serialize, Debug, PartialEq)]
struct Evaluation {
    static_value: Value,
    search_value: Option<Value>,
    analysis_value: Option<Value>,
    comment: Option<String>,
}

fn black_score(side: Side, value: Value) -> Value {
    if side == Side::Black {
        value
    } else {
        -value
    }
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ScoreKind {
    #[default]
    Match,
    Analysis,
    Review,
}

fn parse_review(text: &str) -> Option<(Value, &str)> {
    let (value, pv) = text
        .lines()
        .next()?
        .strip_prefix("評価値 ")?
        .split_once("（先手視点） 読み筋 ")?;
    if !value.starts_with(['+', '-']) || !pv.starts_with(['▲', '△']) {
        return None;
    }
    Some((value.parse().ok()?, pv))
}

fn review_comment(score: Value, line: &str, previous: Option<&str>) -> String {
    let mut comment = format!("評価値 {score:+}（先手視点） 読み筋 {line}");
    let Some(text) = previous.filter(|s| !s.is_empty()) else {
        return comment;
    };
    let notes = if parse_review(text).is_some() {
        text.split_once('\n').map(|(_, tail)| tail)
    } else {
        Some(text)
    };
    if let Some(notes) = notes {
        comment.push('\n');
        comment.push_str(notes);
    }
    comment
}

impl Evaluation {
    fn set(&mut self, kind: ScoreKind, score: Option<Value>) {
        match kind {
            ScoreKind::Match => self.search_value = score,
            ScoreKind::Analysis | ScoreKind::Review => self.analysis_value = score,
        }
    }

    fn new(position: &Position) -> Self {
        Self {
            static_value: black_score(position.side, HYBRID.evaluate(position)),
            search_value: None,
            analysis_value: None,
            comment: None,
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
            searches: HashMap::new(),
            initial: Evaluation::new(&position),
            position,
            startpos,
            lines: vec![Line::default()],
            path: vec![],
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
    notation: Vec<Notation>,
    line: usize,
    forks: BTreeMap<usize, Fork>,
    deletions: Vec<Deletion>,
    saved_review: Option<Variation>,
    outcome: Option<&'static str>,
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

    fn legal(&self) -> Vec<Move> {
        let p = &self.position;
        if p.repetition().is_some() {
            return Vec::new();
        }
        p.playable_moves()
    }

    fn selected(&self) -> usize {
        self.path.last().copied().unwrap_or(0)
    }

    fn recorded(&self, index: usize) -> &RecordedMove {
        let line = &self.lines[self.path[index]];
        &line.moves[index - line.from]
    }

    fn current_evaluation(&mut self) -> &mut Evaluation {
        if self.current == 0 {
            return &mut self.initial;
        }
        let index = self.current - 1;
        let line = &mut self.lines[self.path[index]];
        &mut line.moves[index - line.from].evaluation
    }

    fn owner(&self, ply: usize) -> usize {
        self.path[..ply].last().copied().unwrap_or(0)
    }

    fn forks(&self) -> BTreeMap<usize, Fork> {
        let mut forks = BTreeMap::new();
        for (id, branch) in self.lines.iter().enumerate().skip(1) {
            let from = branch.from;
            if from >= self.path.len() || self.owner(from) != branch.parent {
                continue;
            }
            let fork = forks.entry(from + 1).or_insert_with(|| {
                let parent = &self.lines[branch.parent];
                let original = &parent.moves[from - parent.from];
                Fork {
                    selected: self.path[from],
                    choices: vec![(branch.parent, original.notation.text.clone())],
                }
            });
            fork.choices
                .push((id, branch.moves[0].notation.text.clone()));
        }
        forks
    }

    // Only branches that share the deleted move disappear. Alternatives to
    // that move itself have the same prefix length as keep and survive.
    fn descendants(&self, keep: usize) -> (Vec<bool>, usize) {
        let owner = self.path[keep];
        let line = &self.lines[owner];
        let mut count = line.moves.len() - (keep - line.from);
        let mut removed = vec![false; self.lines.len()];
        for (id, branch) in self.lines.iter().enumerate().skip(owner + 1) {
            if removed[branch.parent] || (branch.parent == owner && branch.from > keep) {
                removed[id] = true;
                count += branch.moves.len();
            }
        }
        (removed, count)
    }

    // Offer the latest move by each player, most recent first.
    fn deletions(&self) -> Vec<Deletion> {
        let mut options = Vec::new();
        let mut side = self.position.side;
        for keep in (0..self.current).rev() {
            if self.recorded(keep).mv != MOVE_DEMISE {
                side = !side;
            }
            let name = if side == Side::Black { "b" } else { "w" };
            if options.iter().any(|d: &Deletion| d.side == name) {
                continue;
            }
            options.push(Deletion {
                ply: keep + 1,
                side: name,
                count: self.descendants(keep).1,
            });
            if options.len() == 2 {
                break;
            }
        }
        options
    }

    fn delete(&mut self, ply: usize, expected: usize) -> Reply {
        if ply == 0 || ply > self.current {
            return Err((StatusCode::BAD_REQUEST, "削除する手がありません。"));
        }
        let keep = ply - 1;
        let (mut removed, count) = self.descendants(keep);
        if count != expected {
            return Err((
                StatusCode::CONFLICT,
                "削除する手数が変わりました。棋譜を確認してください。",
            ));
        }
        self.rewind(keep);
        let owner = self.path[keep];
        self.path.truncate(keep);
        let line = &mut self.lines[owner];
        line.moves.truncate(keep - line.from);
        let remaining = self.owner(keep);

        // Compact line IDs in creation order. When the original continuation
        // disappears, splice its oldest surviving alternative into its place.
        let mut ids = vec![0; self.lines.len()];
        if owner != remaining {
            removed[owner] = true;
        } else if let Some(next) = self
            .lines
            .iter()
            .enumerate()
            .skip(owner + 1)
            .find_map(|(id, line)| (line.parent == owner && line.from == keep).then_some(id))
        {
            let moves = std::mem::take(&mut self.lines[next].moves);
            self.lines[owner].moves.extend(moves);
            removed[next] = true;
            ids[next] = owner;
        }
        let mut retained = Vec::new();
        for (id, mut line) in self.lines.drain(..).enumerate() {
            if !removed[id] {
                ids[id] = retained.len();
                line.parent = ids[line.parent];
                retained.push(line);
            }
        }
        self.lines = retained;
        // All owners of the retained prefix precede the removed lines.
        let line = &self.lines[remaining];
        self.path.resize(line.from + line.moves.len(), remaining);
        self.searches.clear();
        self.revision += 1;
        Ok(self.snapshot())
    }

    fn snapshot(&self) -> Json<Snapshot> {
        let legal = self.legal();
        let moves = (0..self.path.len()).map(|i| self.recorded(i));
        let evaluations: Vec<_> = std::iter::once(self.initial.clone())
            .chain(moves.clone().map(|m| m.evaluation.clone()))
            .collect();
        let saved_review = evaluations[self.current]
            .comment
            .as_deref()
            .and_then(parse_review)
            .and_then(|(value, pv)| Variation::from_review(&self.position, value, pv));
        Json(Snapshot {
            mfen: self.position.to_string(),
            startpos: self.startpos.clone(),
            line: self.selected(),
            forks: self.forks(),
            deletions: self.deletions(),
            saved_review,
            evaluations,
            moves: moves.clone().map(|m| m.mfen.clone()).collect(),
            notation: moves.map(|m| m.notation.clone()).collect(),
            outcome: notation::outcome(&self.position, legal.is_empty()),
            current: self.current,
            revision: self.revision,
            legal: legal
                .into_iter()
                .map(|mv| move_to_mfen(mv, self.position.side))
                .collect(),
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
        self.searches.clear();
        self.revision += 1;
        Ok(self.snapshot())
    }

    fn append(&mut self, name: &str) -> Result<(), Error> {
        let legal = self.legal();
        let mv = legal
            .iter()
            .copied()
            .find(|&mv| move_to_mfen(mv, self.position.side) == name)
            .ok_or((StatusCode::BAD_REQUEST, "この局面では指せない手です。"))?;
        let mut line = self.selected();
        if self.current < self.path.len() {
            if self.recorded(self.current).mv == mv {
                return self.navigate(line, self.current + 1);
            }
            let parent = self.owner(self.current);
            if let Some(existing) = self.lines.iter().enumerate().find_map(|(id, candidate)| {
                let continuation = if id == parent {
                    candidate.moves.get(self.current - candidate.from)
                } else if candidate.parent == parent && candidate.from == self.current && id != 0 {
                    candidate.moves.first()
                } else {
                    None
                };
                continuation.filter(|m| m.mv == mv).map(|_| id)
            }) {
                return self.navigate(existing, self.current + 1);
            }
            line = self.lines.len();
            self.lines.push(Line {
                parent,
                from: self.current,
                moves: vec![],
            });
            self.path.truncate(self.current);
        }
        let notation = notation::play(&mut self.position, mv, &legal);
        self.lines[line].moves.push(RecordedMove {
            mv,
            mfen: name.into(),
            notation,
            evaluation: Evaluation::new(&self.position),
        });
        self.path.push(line);
        self.current += 1;
        Ok(())
    }

    fn navigate(&mut self, line: usize, target: usize) -> Result<(), Error> {
        let selected = self
            .lines
            .get(line)
            .ok_or((StatusCode::BAD_REQUEST, "指定された分岐はありません。"))?;
        let len = selected.from + selected.moves.len();
        if target > len {
            return Err((
                StatusCode::BAD_REQUEST,
                "指定された手数は棋譜にありません。",
            ));
        }
        if line != self.selected() {
            let mut path = vec![line; len];
            let mut child = selected;
            while child.from > 0 {
                let parent = &self.lines[child.parent];
                path[parent.from..child.from].fill(child.parent);
                child = parent;
            }
            let shared = self
                .path
                .iter()
                .zip(&path)
                .take_while(|(a, b)| a == b)
                .count();
            self.rewind(shared);
            self.path = path;
        }
        self.rewind(target);
        while self.current < target {
            self.position.do_move(self.recorded(self.current).mv, None);
            self.current += 1;
        }
        Ok(())
    }

    fn rewind(&mut self, target: usize) {
        while self.current > target {
            self.current -= 1;
            self.position.undo_move(self.recorded(self.current).mv);
        }
    }

    fn seek(&mut self, target: usize) -> Reply {
        self.select(self.selected(), target)
    }

    fn select(&mut self, line: usize, target: usize) -> Reply {
        self.navigate(line, target)?;
        self.searches.clear();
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

#[derive(Deserialize, Serialize)]
pub struct Record {
    startpos: String,
    #[serde(flatten)]
    main: SavedLine,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    branches: Vec<SavedBranch>,
}

#[derive(Deserialize, Serialize)]
struct SavedBranch {
    parent: usize,
    from: usize,
    #[serde(flatten)]
    line: SavedLine,
}

#[derive(Deserialize, Serialize)]
struct SavedLine {
    moves: Vec<String>,
    search_values: Option<Vec<Option<Value>>>,
    analysis_values: Option<Vec<Option<Value>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    comments: Option<Vec<Option<String>>>,
}

impl SavedLine {
    fn save(line: &Line, initial: Option<&Evaluation>) -> Self {
        let scores = initial
            .into_iter()
            .chain(line.moves.iter().map(|m| &m.evaluation));
        Self {
            moves: line.moves.iter().map(|m| m.mfen.clone()).collect(),
            search_values: Some(scores.clone().map(|e| e.search_value).collect()),
            analysis_values: Some(scores.clone().map(|e| e.analysis_value).collect()),
            comments: scores
                .clone()
                .any(|e| e.comment.is_some())
                .then(|| scores.map(|e| e.comment.clone()).collect()),
        }
    }

    fn replay(self, game: &mut Game, id: usize) -> Result<(), Error> {
        let len = self.moves.len() + usize::from(id == 0);
        for scores in [&self.search_values, &self.analysis_values]
            .into_iter()
            .flatten()
        {
            if scores.len() != len {
                return Err((StatusCode::BAD_REQUEST, "評価値の数が棋譜と一致しません。"));
            }
        }
        if self.comments.as_ref().is_some_and(|c| c.len() != len) {
            return Err((
                StatusCode::BAD_REQUEST,
                "コメントの数が棋譜と一致しません。",
            ));
        }
        let restore = |evaluation: &mut Evaluation, i: usize| {
            evaluation.search_value = self.search_values.as_ref().and_then(|v| v[i]);
            evaluation.comment = self.comments.as_ref().and_then(|v| v[i].clone());
            evaluation.analysis_value =
                self.analysis_values
                    .as_ref()
                    .and_then(|v| v[i])
                    .or_else(|| {
                        evaluation
                            .comment
                            .as_deref()
                            .and_then(parse_review)
                            .map(|(score, _)| score)
                    });
        };
        if id == 0 {
            restore(&mut game.initial, 0);
        }
        for (i, name) in self.moves.into_iter().enumerate() {
            game.append(&name)?;
            if game.selected() != id {
                return Err((StatusCode::BAD_REQUEST, "分岐の指し手が重複しています。"));
            }
            restore(game.current_evaluation(), i + usize::from(id == 0));
        }
        Ok(())
    }
}

impl Record {
    fn save(game: &Game) -> Self {
        Self {
            startpos: game.startpos.clone(),
            main: SavedLine::save(&game.lines[0], Some(&game.initial)),
            branches: game
                .lines
                .iter()
                .skip(1)
                .map(|line| SavedBranch {
                    parent: line.parent,
                    from: line.from,
                    line: SavedLine::save(line, None),
                })
                .collect(),
        }
    }

    fn replay(self) -> Result<Game, Error> {
        let mut game = Game::from_start(self.startpos, 0)?;
        self.main.replay(&mut game, 0)?;
        for branch in self.branches {
            let id = game.lines.len();
            let invalid = (StatusCode::BAD_REQUEST, "棋譜の分岐位置が不正です。");
            let parent = game.lines.get(branch.parent).ok_or(invalid)?;
            if branch.line.moves.is_empty()
                || (branch.parent != 0 && branch.from <= parent.from)
                || branch.from >= parent.from + parent.moves.len()
            {
                return Err(invalid);
            }
            game.navigate(branch.parent, branch.from)?;
            branch.line.replay(&mut game, id)?;
        }
        game.navigate(0, game.lines[0].moves.len())?;
        Ok(game)
    }
}

#[derive(Deserialize)]
pub struct Export {
    revision: u64,
}

pub async fn get_record(
    State(state): State<Shared>,
    Query(query): Query<Export>,
) -> Result<Json<Record>, Error> {
    let game = state.lock().unwrap();
    game.check_revision(Some(query.revision))?;
    Ok(Json(Record::save(&game)))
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
pub struct Delete {
    revision: u64,
    ply: usize,
    count: usize,
}

pub async fn post_delete(State(state): State<Shared>, Json(d): Json<Delete>) -> Reply {
    let mut game = state.lock().unwrap();
    game.check_revision(Some(d.revision))?;
    game.delete(d.ply, d.count)
}

#[derive(Deserialize)]
pub struct Current {
    line: Option<usize>,
    current: usize,
    revision: Option<u64>,
}

pub async fn post_current(State(state): State<Shared>, Json(c): Json<Current>) -> Reply {
    let mut game = state.lock().unwrap();
    game.check_revision(c.revision)?;
    match c.line {
        Some(line) => game.select(line, c.current),
        None => game.seek(c.current),
    }
}

#[derive(Deserialize)]
pub struct Go {
    #[serde(default)]
    score_kind: ScoreKind,
    multipv: Option<usize>,
    #[serde(deserialize_with = "Option::deserialize")]
    time: Option<f64>,
    revision: Option<u64>,
    mfen: Option<String>,
}

#[derive(Serialize)]
struct Variation {
    mfen: String,
    value: Value,
    pv: Vec<String>,
    notation: Vec<Notation>,
    positions: Vec<String>,
    outcome: Option<&'static str>,
}

impl Variation {
    // Review comments use Black's perspective, even when White is to move.
    fn from_review(root: &Position, value: Value, text: &str) -> Option<Self> {
        let mut position = root.clone();
        let mut positions = vec![root.to_string()];
        let mut notation = Vec::new();
        let mut moves = Vec::new();
        let mut words = text.split_whitespace().peekable();
        let mut legal = position.playable_moves();
        while let Some(&word) = words.peek() {
            if !word.starts_with(['▲', '△']) {
                break;
            }
            if moves.len() >= MAX_PLY || position.repetition().is_some() {
                return None;
            }
            let side = position.side;
            let (mv, label) = notation::play_text(&mut position, word, &legal)?;
            moves.push(move_to_mfen(mv, side));
            notation.push(label);
            positions.push(position.to_string());
            legal = position.playable_moves();
            words.next();
        }
        let outcome = notation::outcome(&position, legal.is_empty());
        if let Some(result) = words.next() {
            if Some(result) != outcome || words.next().is_some() {
                return None;
            }
        }
        let mut moves = moves.into_iter();
        Some(Self {
            mfen: moves.next()?,
            value,
            pv: moves.collect(),
            notation,
            positions,
            outcome,
        })
    }
}

#[derive(Serialize, Default)]
pub struct Bestmove {
    #[serde(skip_serializing_if = "Option::is_none")]
    comment: Option<String>,
    variations: Vec<Variation>,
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

impl Bestmove {
    fn from_search(info: Option<&SearchInfo>, root: &Position) -> Self {
        let Some(info) = info else {
            return Self {
                mfen: "resign".into(),
                ..Self::default()
            };
        };
        let side = root.side;
        let root_moves = root.playable_moves();
        let variations: Vec<_> = info
            .variations()
            .map(|(mv, value, line)| {
                let mut p = root.clone();
                let mut notation = vec![notation::play(&mut p, *mv, &root_moves)];
                let mut positions = vec![root.to_string(), p.to_string()];
                let mut pv = Vec::with_capacity(line.len());
                let mut legal = p.playable_moves();
                for &reply in line {
                    pv.push(move_to_mfen(reply, p.side));
                    notation.push(notation::play(&mut p, reply, &legal));
                    positions.push(p.to_string());
                    legal = p.playable_moves();
                }
                Variation {
                    mfen: move_to_mfen(*mv, side),
                    value: *value,
                    pv,
                    notation,
                    positions,
                    outcome: notation::outcome(&p, legal.is_empty()),
                }
            })
            .collect();
        Self {
            comment: None,
            mfen: variations[0].mfen.clone(),
            pv: variations[0].pv.clone(),
            variations,
            value: info.value,
            rates: info.rates(),
            stats: info.stats,
            iterations: info.iterations.clone(),
            depth: info.depth,
            seldepth: info.seldepth,
            nodes: info.nodes,
            nps: info.nps,
            elapsed_ms: info.elapsed.as_millis() as u64,
            hashfull: info.hashfull,
            root_moves: info
                .root_moves
                .iter()
                .map(|&(mv, value, _)| (move_to_mfen(mv, side), value))
                .collect(),
        }
    }
}

struct Analysis {
    state: Shared,
    position: Position,
    revision: u64,
    record_search: Option<ScoreKind>,
    id: u64,
    token: Weak<()>,
    time: Option<f64>,
    multipv: usize,
}

impl Analysis {
    fn prepare(state: Shared, go: Go) -> Result<Self, Error> {
        let multipv = go.multipv.unwrap_or(1);
        if multipv == 0 {
            return Err((
                StatusCode::BAD_REQUEST,
                "読み筋の本数は正の整数で指定してください。",
            ));
        }
        if go
            .time
            .is_some_and(|t| t < 0.1 || std::time::Duration::try_from_secs_f64(t).is_err())
        {
            return Err((
                StatusCode::BAD_REQUEST,
                "時間の上限は 0.1 秒以上で指定してください。",
            ));
        }
        let record_search = go.mfen.is_none().then_some(go.score_kind);
        let mut game = state.lock().unwrap();
        let revision = game.revision;
        game.check_revision(go.revision)?;
        let position = match go.mfen {
            Some(s) => s
                .parse()
                .map_err(|_| (StatusCode::BAD_REQUEST, "局面が不正です。"))?,
            None => game.position.clone(),
        };
        if position.repetition().is_some() {
            return Err((StatusCode::BAD_REQUEST, "千日手で終局しています。"));
        }
        let token = Arc::new(());
        let id = NEXT_SEARCH.fetch_add(1, Ordering::Relaxed);
        let weak = Arc::downgrade(&token);
        game.searches.insert(id, token);
        drop(game);
        Ok(Self {
            id,
            token: weak,
            state,
            position,
            revision,
            record_search,
            time: go.time,
            multipv,
        })
    }

    fn run(mut self, stream: Option<&mpsc::UnboundedSender<Event>>) -> Result<Bestmove, Error> {
        let root = self.position.clone();
        let disconnected = || stream.is_some_and(|tx| tx.is_closed());
        let info = search_with_progress(
            &mut self.position,
            self.time,
            self.multipv,
            || disconnected() || self.token.strong_count() == 0,
            |info| {
                if let Some(tx) = stream {
                    let _ = tx.send(Event::Info(Bestmove::from_search(Some(info), &root)));
                }
            },
        );
        let mut best = Bestmove::from_search(info.as_ref(), &root);
        let mut game = self.state.lock().unwrap();
        game.searches.remove(&self.id);
        game.check_revision(Some(self.revision))?;
        if let (Some(kind), Some(result)) = (self.record_search, &info) {
            if !disconnected() {
                let evaluation = game.current_evaluation();
                let score = black_score(root.side, result.value);
                evaluation.set(kind, Some(score));
                if let ScoreKind::Review = kind {
                    let first = &best.variations[0];
                    let line = first
                        .notation
                        .iter()
                        .map(|m| m.text.as_str())
                        .chain(first.outcome)
                        .collect::<Vec<_>>()
                        .join(" ");
                    let comment = review_comment(score, &line, evaluation.comment.as_deref());
                    evaluation.comment = Some(comment.clone());
                    best.comment = Some(comment);
                }
            }
        }
        drop(game);
        Ok(best)
    }
}

pub async fn post_bestmove(
    State(state): State<Shared>,
    Json(go): Json<Go>,
) -> Result<Json<Bestmove>, Error> {
    if go.time.is_none() {
        return Err((
            StatusCode::BAD_REQUEST,
            "上限なしの検討には配信用 API を使ってください。",
        ));
    }
    let analysis = Analysis::prepare(state, go)?;
    tokio::task::spawn_blocking(move || analysis.run(None))
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "探索に失敗しました。"))?
        .map(Json)
}

#[derive(Serialize)]
#[serde(tag = "type", content = "data", rename_all = "lowercase")]
enum Event {
    Info(Bestmove),
    Bestmove(Bestmove),
    Error { status: u16, message: &'static str },
}

#[derive(Deserialize)]
pub struct Stop {
    id: u64,
}

pub async fn post_stop(State(state): State<Shared>, Json(stop): Json<Stop>) -> Json<bool> {
    Json(state.lock().unwrap().searches.remove(&stop.id).is_some())
}

pub async fn post_stream(
    State(state): State<Shared>,
    Json(go): Json<Go>,
) -> Result<impl IntoResponse, Error> {
    let analysis = Analysis::prepare(state, go)?;
    let id = analysis.id.to_string();
    // At most one event per depth plus the final result. Never block the search on I/O.
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::task::spawn_blocking(move || {
        let event = match analysis.run(Some(&tx)) {
            Ok(best) => Event::Bestmove(best),
            Err((status, message)) => Event::Error {
                status: status.as_u16(),
                message,
            },
        };
        let _ = tx.send(event);
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        let event = rx.recv().await?;
        let line = serde_json::to_string(&event).map(|mut json| {
            json.push('\n');
            json
        });
        Some((line, rx))
    });
    Ok((
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/x-ndjson".to_owned(),
            ),
            (SEARCH_ID, id),
        ],
        Body::from_stream(stream),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notation_follows_the_selected_line() {
        let mut game = Game::default();
        for name in ["A2A3", "B7B6", "A1A2", "B8C6", "A2F7S", "F8F7", "D4H"] {
            game.append(name).unwrap();
        }
        let snapshot = game.seek(1).unwrap();
        let labels: Vec<_> = snapshot.notation.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(
            labels,
            [
                "▲歩a3",
                "△歩b6",
                "▲弓a2",
                "△騎c6",
                "▲射×f7",
                "△将×f7",
                "▲重打d4"
            ]
        );
        assert!(snapshot.notation[4].description.contains("a2の弓"));
        let replaced = game.play("G7G6").unwrap();
        assert_eq!(replaced.notation.len(), 2);
        assert_eq!(replaced.notation[1].text, "△歩g6");
    }

    #[test]
    fn mate_and_perpetual_check_name_the_winner() {
        let mut game = Game::from_start("k7/3N4/1K6/3N4/8/8/8/8 b - 0 0".into(), 0).unwrap();
        assert_eq!(game.play("D5C7").unwrap().outcome, Some("先手勝ち"));
        let mut game = Game::from_start("8/4k3/8/8/3N4/8/8/K7 b - 0 0".into(), 0).unwrap();
        for _ in 0..2 {
            for name in ["D4F5", "E7E6", "F5D4", "E6E7"] {
                game.append(name).unwrap();
            }
        }
        assert_eq!(game.snapshot().outcome, Some("後手勝ち"));
    }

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
        assert_eq!(end.outcome, Some("千日手"));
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
    fn seek_and_revisit_continuations() {
        let mut game = Game::default();
        let first = game.play("B1A3").unwrap();
        let second = game.play("G7G6").unwrap();
        assert_eq!(game.seek(0).unwrap().mfen, INITIAL);
        assert_eq!(game.seek(2).unwrap().mfen, second.mfen);
        let restored = game.seek(1).unwrap();
        assert_eq!(restored.mfen, first.mfen);
        assert_eq!(restored.moves, second.moves);
        assert_eq!(game.play("A7A6").unwrap().moves, ["B1A3", "A7A6"]);
        game.current_evaluation().analysis_value = Some(123);
        let branch = game.play("B2B3").unwrap();
        assert_eq!(branch.line, 1);
        assert_eq!(
            branch.forks[&2].choices,
            [(0, "△歩g6".into()), (1, "△歩a6".into())]
        );
        let _ = game.seek(1).unwrap();
        assert_eq!(game.play("G7G6").unwrap().mfen, second.mfen);
        let _ = game.seek(1).unwrap();
        let revisited = game.play("A7A6").unwrap();
        assert_eq!(revisited.line, 1);
        assert_eq!(revisited.moves, branch.moves);
        assert_eq!(revisited.evaluations, branch.evaluations);
        assert_eq!(game.play("B2B3").unwrap().mfen, branch.mfen);
        assert_eq!(game.seek(0).unwrap().mfen, INITIAL);
    }

    #[test]
    fn nested_and_sibling_lines_survive_export() {
        let mut game = Game::default();
        game.append("B1A3").unwrap();
        let main = game.play("G7G6").unwrap();
        game.navigate(0, 0).unwrap();
        game.append("D").unwrap();
        game.append("A2A3").unwrap();
        game.current_evaluation().comment = Some("共有".into());
        let sibling = game.play("A7A6").unwrap();
        game.navigate(1, 2).unwrap();
        game.append("G7G6").unwrap();
        game.current_evaluation().search_value = Some(-45);
        let nested = game.play("B2B3").unwrap();
        assert_eq!(nested.forks[&1].selected, 1);
        assert_eq!(nested.forks[&3].selected, 2);
        game.navigate(2, 0).unwrap();
        game.append("A2A3").unwrap();
        let saved = serde_json::to_value(Record::save(&game)).unwrap();
        let mut restored = serde_json::from_value::<Record>(saved.clone())
            .unwrap()
            .replay()
            .unwrap();
        assert_eq!(restored.snapshot().mfen, main.mfen);
        assert_eq!(restored.snapshot().forks[&1].choices.len(), 3);
        assert_eq!(restored.snapshot().forks.len(), 1);
        for expected in [&nested, &sibling, &main] {
            let actual = restored.select(expected.line, expected.current).unwrap();
            assert_eq!(actual.mfen, expected.mfen);
            assert_eq!(actual.moves, expected.moves);
            assert_eq!(actual.evaluations, expected.evaluations);
        }
        assert!(restored.select(99, 0).is_err());
        assert!(restored.select(1, 4).is_err());
        assert_eq!(restored.snapshot().line, 0);
        for (key, value) in [
            ("parent", serde_json::json!(2)),
            ("from", serde_json::json!(3)),
            ("moves", serde_json::json!(["A7A6", "B2B3"])),
            ("moves", serde_json::json!(["G7G6", "A1A1"])),
            ("analysis_values", serde_json::json!([])),
        ] {
            let mut invalid = saved.clone();
            invalid["branches"][1][key] = value;
            assert!(serde_json::from_value::<Record>(invalid)
                .unwrap()
                .replay()
                .is_err());
        }
    }

    #[test]
    fn delete_counts_hidden_descendants_and_preserves_siblings() {
        let mut game = Game::default();
        game.append("B1A3").unwrap();
        let first = game.snapshot();
        game.append("G7G6").unwrap();
        game.append("B2B3").unwrap();
        game.navigate(0, 1).unwrap();
        game.append("A7A6").unwrap();
        game.current_evaluation().comment = Some("残す".into());
        game.append("G2G3").unwrap();
        game.navigate(1, 2).unwrap();
        game.append("B2B3").unwrap();
        let alternative = game.snapshot();
        game.navigate(0, 2).unwrap();
        game.append("G2G3").unwrap();
        game.append("B7B6").unwrap();
        game.navigate(3, 3).unwrap();
        game.append("A7A6").unwrap();

        let before = game.seek(2).unwrap();
        assert_eq!(before.deletions[0].count, 5);
        assert_eq!(before.deletions[1].count, 9);
        assert!(game.delete(2, 4).is_err());
        assert!(game.delete(3, 1).is_err());
        assert!(game.delete(0, 1).is_err());
        assert_eq!(game.snapshot().revision, before.revision);
        let after = game.delete(2, 5).unwrap();
        assert_eq!(after.revision, before.revision + 1);
        assert_eq!(after.current, 1);
        assert_eq!(after.mfen, first.mfen);
        assert_eq!(after.moves, ["B1A3", "A7A6", "G2G3"]);
        assert_eq!(after.line, 0);
        assert_eq!(after.forks.len(), 1);
        assert_eq!(after.forks[&3].choices.len(), 2);
        let mut restored = Record::save(&game).replay().unwrap();
        let nested = restored.select(1, 3).unwrap();
        assert_eq!(nested.mfen, alternative.mfen);
        assert_eq!(nested.evaluations, alternative.evaluations);
        let main = restored.delete(3, 1).unwrap();
        assert_eq!(main.moves, after.moves);
        assert_eq!(main.current, 2);
        assert!(main.forks.is_empty());
    }

    #[test]
    fn deleting_a_branch_keeps_the_parent_and_renumbers_later_lines() {
        let mut game = Game::default();
        game.append("B1A3").unwrap();
        game.append("G7G6").unwrap();
        let main = game.snapshot();
        game.navigate(0, 0).unwrap();
        game.append("A2A3").unwrap();
        game.append("A7A6").unwrap();
        game.navigate(1, 1).unwrap();
        game.append("G7G6").unwrap();
        game.navigate(2, 0).unwrap();
        game.append("D").unwrap();
        let _ = game.select(2, 1).unwrap();
        let after = game.delete(1, 3).unwrap();
        assert_eq!(after.mfen, INITIAL);
        assert_eq!(after.moves, main.moves);
        assert_eq!(after.forks[&1].choices[1].0, 1);
        let _ = game.seek(1).unwrap();
        let promoted = game.delete(1, 2).unwrap();
        assert_eq!(promoted.moves, ["D"]);
        assert!(promoted.forks.is_empty());
        let _ = game.seek(1).unwrap();
        let empty = game.delete(1, 1).unwrap();
        assert_eq!(empty.mfen, INITIAL);
        assert!(empty.deletions.is_empty());
        assert!(empty.moves.is_empty());
    }

    #[test]
    fn takeback_finds_the_last_human_turn_across_demises() {
        let mut game = Game::default();
        game.append("B1A3").unwrap();
        assert_eq!(game.deletions().len(), 1);
        assert_eq!(game.deletions()[0].side, "b");
        game.append("D").unwrap();
        game.append("G7G6").unwrap();
        let options = game.deletions();
        assert_eq!(
            (options[0].side, options[0].ply, options[0].count),
            ("w", 3, 1)
        );
        assert_eq!(
            (options[1].side, options[1].ply, options[1].count),
            ("b", 1, 3)
        );
        let start = game.delete(1, 3).unwrap();
        assert_eq!(start.mfen, INITIAL);
        assert!(start.moves.is_empty());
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
        assert_eq!(after.notation[0].text, "▲譲将d2");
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
                    score_kind: ScoreKind::Match,
                    multipv: None,
                    time: Some(0.3),
                    revision: Some(first.revision),
                    mfen,
                }),
            )
        };
        let _ = analyze(Some(INITIAL.into())).await.unwrap();
        assert_eq!(
            state.lock().unwrap().snapshot().evaluations,
            first.evaluations
        );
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
    async fn analysis_replaces_only_the_analysis_score() {
        let state = Arc::new(Mutex::new(Game::default()));
        {
            let mut game = state.lock().unwrap();
            let _ = game.play("B1A3").unwrap();
            game.current_evaluation().search_value = Some(42);
            game.current_evaluation().analysis_value = Some(9999);
        }
        let go = serde_json::from_str(r#"{"time":0.3,"score_kind":"analysis"}"#).unwrap();
        let result = post_bestmove(State(state.clone()), Json(go)).await.unwrap();
        let mut game = state.lock().unwrap();
        let snapshot = game.seek(0).unwrap();
        assert_eq!(snapshot.evaluations[1].search_value, Some(42));
        assert_eq!(snapshot.evaluations[1].analysis_value, Some(-result.value));
        assert_eq!(
            game.play("A2A3").unwrap().evaluations[1].analysis_value,
            None
        );
    }

    #[test]
    fn comments_restore_scores_and_replay_on_the_selected_line() {
        let record: Record = serde_json::from_value(serde_json::json!({
            "startpos": INITIAL,
            "moves": ["B1A3"],
            "comments": ["評価値 +10（先手視点） 読み筋 ▲譲位 ▲騎a3\nメモ", "候補手を検討"],
            "branches": [{
                "parent": 0, "from": 0, "moves": ["A2A3"],
                "analysis_values": [null],
                "comments": ["評価値 -17（先手視点） 読み筋 △歩a6 ▲歩b3\r\n別の手も検討"]
            }]
        }))
        .unwrap();
        let mut game = record.replay().unwrap();
        assert!(game.snapshot().saved_review.is_none());
        let start = game.seek(0).unwrap();
        assert_eq!(start.evaluations[0].analysis_value, Some(10));
        let first = start.saved_review.as_ref().unwrap();
        assert_eq!(first.mfen, "D");
        assert_eq!(first.pv, ["B1A3"]);
        assert_eq!(first.positions[0], INITIAL);
        let branch = game.select(1, 1).unwrap();
        let saved = branch.saved_review.as_ref().unwrap();
        assert_eq!(branch.evaluations[1].analysis_value, Some(-17));
        assert_eq!(saved.value, -17);
        assert_eq!(saved.mfen, "A7A6");
        assert_eq!(saved.pv, ["B2B3"]);
        assert_eq!(saved.positions.len(), 3);
        assert_eq!(saved.positions[0], branch.mfen);
        assert_eq!(saved.positions[1], game.play("A7A6").unwrap().mfen);
        assert_eq!(saved.positions[2], game.play("B2B3").unwrap().mfen);
    }

    #[test]
    fn invalid_review_lines_do_not_change_the_game_or_enable_replay() {
        let mut game = Game::default();
        for text in ["△歩g6", "▲騎a3 △歩a1", "▲騎a3 先手勝ち", "▲騎a3+"] {
            let comment = review_comment(5, text, None);
            game.initial.comment = Some(comment.clone());
            let snapshot = game.snapshot();
            assert!(snapshot.saved_review.is_none());
            assert_eq!(snapshot.mfen, INITIAL);
            assert_eq!(snapshot.evaluations[0].comment.as_ref(), Some(&comment));
        }
    }

    #[test]
    fn review_preserves_notes_and_replaces_only_the_first_generated_line() {
        let notes = "評価値 +10 でも注意\r\n\r\n  ▲騎a3 を検討\n";
        let first = review_comment(10, "▲騎a3 △歩g6", Some(notes));
        assert_eq!(
            first,
            format!("評価値 +10（先手視点） 読み筋 ▲騎a3 △歩g6\n{notes}")
        );
        let next = review_comment(-12, "△歩a6", Some(&first));
        assert_eq!(
            next,
            format!("評価値 -12（先手視点） 読み筋 △歩a6\n{notes}")
        );
        let old = "評価値 -12（先手視点） 読み筋 △歩a6";
        assert_eq!(
            review_comment(0, "▲騎a3", Some(old)),
            review_comment(0, "▲騎a3", None)
        );
        assert_eq!(review_comment(-12, "△歩a6", Some("")), old);
    }

    #[tokio::test]
    async fn only_review_records_the_top_line_and_its_original_score() {
        let state = Arc::new(Mutex::new(Game::default()));
        let _ = state.lock().unwrap().play("B1A3").unwrap();
        state.lock().unwrap().current_evaluation().comment = Some("候補手\n次の一手".into());
        let search = |score_kind| {
            post_bestmove(
                State(state.clone()),
                Json(Go {
                    score_kind,
                    time: Some(0.3),
                    multipv: Some(2),
                    revision: None,
                    mfen: None,
                }),
            )
        };
        let review = search(ScoreKind::Review).await.unwrap();
        let first = &review.variations[0];
        let line = first
            .notation
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let expected = format!(
            "評価値 {:+}（先手視点） 読み筋 {line}\n候補手\n次の一手",
            -first.value
        );
        assert_eq!(review.comment.as_ref(), Some(&expected));
        for kind in [ScoreKind::Analysis, ScoreKind::Match] {
            assert!(search(kind).await.unwrap().comment.is_none());
            assert_eq!(
                state.lock().unwrap().snapshot().evaluations[1]
                    .comment
                    .as_ref(),
                Some(&expected)
            );
        }
        let mut game = state.lock().unwrap();
        let _ = game.seek(0).unwrap();
        assert!(game.play("A2A3").unwrap().evaluations[1].comment.is_none());
    }

    #[tokio::test]
    async fn unlimited_stream_can_be_stopped_without_affecting_other_searches() {
        use futures_util::StreamExt;
        let state = Arc::new(Mutex::new(Game::default()));
        assert!(serde_json::from_str::<Go>("{}").is_err());
        let go = || serde_json::from_str::<Go>(r#"{"time":null,"multipv":2}"#).unwrap();
        assert!(matches!(
            post_bestmove(State(state.clone()), Json(go())).await,
            Err((StatusCode::BAD_REQUEST, _))
        ));
        let other = Analysis::prepare(state.clone(), go()).unwrap();
        let response = post_stream(State(state.clone()), Json(go()))
            .await
            .unwrap()
            .into_response();
        let id = response.headers()[SEARCH_ID]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        let mut stream = response.into_body().into_data_stream();
        let first: serde_json::Value =
            serde_json::from_slice(&stream.next().await.unwrap().unwrap()).unwrap();
        assert_eq!(first["type"], "info");
        assert!(state.lock().unwrap().snapshot().evaluations[0]
            .search_value
            .is_none());
        assert!(post_stop(State(state.clone()), Json(Stop { id })).await.0);
        let mut last = first;
        while let Some(chunk) = stream.next().await {
            last = serde_json::from_slice(&chunk.unwrap()).unwrap();
        }
        assert_eq!(last["type"], "bestmove");
        assert_eq!(last["data"]["variations"].as_array().unwrap().len(), 2);
        assert!(state.lock().unwrap().snapshot().evaluations[0]
            .search_value
            .is_some());
        assert!(other.token.upgrade().is_some());
        let _ = state.lock().unwrap().play("B1A3").unwrap();
        assert!(other.token.upgrade().is_none());
        assert!(matches!(other.run(None), Err((StatusCode::CONFLICT, _))));
    }

    #[tokio::test]
    async fn stream_publishes_ranked_depths_then_one_final_result() {
        let state = Arc::new(Mutex::new(Game::default()));
        let go = Go {
            score_kind: ScoreKind::Match,
            time: Some(0.3),
            revision: Some(0),
            mfen: None,
            multipv: Some(3),
        };
        let response = post_stream(State(state.clone()), Json(go))
            .await
            .unwrap()
            .into_response();
        assert_eq!(response.headers()["content-type"], "application/x-ndjson");
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 22)
            .await
            .unwrap();
        let mut events: Vec<serde_json::Value> = std::str::from_utf8(&bytes)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let last = events.pop().unwrap();
        assert_eq!(last["type"], "bestmove");
        assert!(!events.is_empty());
        for (i, event) in events.iter().enumerate() {
            assert_eq!(event["type"], "info");
            let data = &event["data"];
            assert_eq!(data["depth"], i + 1);
            let lines = data["variations"].as_array().unwrap();
            assert_eq!(lines.len(), 3);
            for line in lines {
                let mut replay = Game::default();
                let mut positions = vec![replay.position.to_string()];
                replay.append(line["mfen"].as_str().unwrap()).unwrap();
                positions.push(replay.position.to_string());
                for reply in line["pv"].as_array().unwrap() {
                    replay.append(reply.as_str().unwrap()).unwrap();
                    positions.push(replay.position.to_string());
                }
                assert_eq!(line["positions"], serde_json::json!(positions));
                let snapshot = replay.snapshot();
                assert_eq!(line["notation"], serde_json::json!(snapshot.notation));
                assert_eq!(line["outcome"], serde_json::json!(snapshot.outcome));
            }
            for key in ["mfen", "value", "pv"] {
                assert_eq!(lines[0][key], data[key]);
            }
        }
        let best = &last["data"];
        assert_eq!(
            best["variations"],
            events.last().unwrap()["data"]["variations"]
        );
        let game = state.lock().unwrap();
        assert_eq!(game.current, 0);
        assert_eq!(
            game.initial.search_value.unwrap(),
            best["value"].as_i64().unwrap() as Value
        );
    }

    #[test]
    fn invalid_count_and_cancelled_stream_do_not_update_the_record() {
        let state = Arc::new(Mutex::new(Game::default()));
        let go = |multipv| Go {
            score_kind: ScoreKind::Match,
            time: Some(1.0),
            revision: None,
            mfen: None,
            multipv: Some(multipv),
        };
        assert!(matches!(
            Analysis::prepare(state.clone(), go(0)),
            Err((StatusCode::BAD_REQUEST, _))
        ));
        let job = Analysis::prepare(state.clone(), go(2)).unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        drop(rx);
        assert_eq!(job.run(Some(&tx)).unwrap().depth, 0);
        assert_eq!(
            state.lock().unwrap().snapshot().evaluations[0].search_value,
            None
        );
    }

    #[tokio::test]
    async fn analysis_does_not_change_the_record() {
        let state = Arc::new(Mutex::new(Game::default()));
        let go = Go {
            score_kind: ScoreKind::Match,
            multipv: None,
            time: Some(1.0),
            revision: Some(0),
            mfen: None,
        };
        let result = post_bestmove(State(state.clone()), Json(go)).await.unwrap();
        let mut game = state.lock().unwrap();
        assert_eq!(game.position.to_string(), INITIAL);
        assert_eq!(game.revision, 0);
        assert!(game.path.is_empty());
        assert!(result.depth > 0);
        assert_eq!(result.variations.len(), 1);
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
        assert_eq!(reset.evaluations, Game::default().snapshot().evaluations);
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
            branches: vec![],
            main: SavedLine {
                moves: end.moves.clone(),
                search_values: Some(vec![None, Some(123), None]),
                analysis_values: Some(vec![Some(45), Some(-7), None]),
                comments: Some(vec![
                    None,
                    Some("評価値 +12（先手視点） 読み筋 ▲騎a3".into()),
                    None,
                ]),
            },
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
        assert_eq!(restored.notation[0].text, "▲譲位");
        assert_eq!(restored.notation[1].text, "▲騎a3");
        assert_eq!(
            restored.evaluations[1].comment.as_deref(),
            Some("評価値 +12（先手視点） 読み筋 ▲騎a3")
        );
        assert_eq!(restored.evaluations[1].analysis_value, Some(-7));
        assert_eq!(restored.evaluations[1].search_value, Some(123));
        assert_eq!(
            restored.evaluations[1].static_value,
            transfer.evaluations[1].static_value
        );
        let replay = state.lock().unwrap().seek(1).unwrap();
        assert_eq!(replay.mfen, transfer.mfen);
        assert_eq!(replay.saved_review.as_ref().unwrap().value, 12);
    }

    #[tokio::test]
    async fn invalid_or_stale_import_preserves_the_entire_record() {
        let state = Arc::new(Mutex::new(Game::default()));
        let before = state.lock().unwrap().play("A2A3").unwrap();
        let import = |revision, search_values, reply: &str| {
            let record = Record {
                startpos: INITIAL.into(),
                branches: vec![],
                main: SavedLine {
                    moves: vec!["B1A3".into(), reply.into()],
                    search_values,
                    analysis_values: None,
                    comments: None,
                },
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
