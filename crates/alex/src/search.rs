use std::{
    mem::MaybeUninit,
    time::{Duration, Instant},
};

use super::{
    eval::{eval, initialize},
    movegen::{GenType, MoveList},
    movepick::MovePicker,
    position::Position,
    types::{Move, Value, MAX_PLY, VALUE_INF, VALUE_WIN},
};

struct TimeKeeper {
    start: Instant,
    duration: Duration,
    nodes: u64,
}

impl TimeKeeper {
    fn new(duration: Duration) -> Self {
        Self {
            start: Instant::now(),
            duration,
            nodes: 0,
        }
    }

    fn expired(&self) -> bool {
        self.start.elapsed() >= self.duration
    }

    fn visit_node(&mut self) -> Option<()> {
        self.nodes += 1;
        if self.nodes % 256 == 0 && self.expired() {
            return None;
        }
        Some(())
    }
}

pub struct SearchInfo {
    pub mv: Move,
    pub depth: usize,
    pub value: Value,
    pub root_moves: Vec<(Move, Value, Vec<Move>)>,
}

pub fn search(position: &mut Position, time: f64) -> Option<SearchInfo> {
    let mut moves = MoveList::new();
    moves.generate(position, GenType::Legal);
    if moves.size == 0 {
        return None;
    }
    // One-time evaluation table construction is not part of the thinking time.
    initialize();
    let mut keeper = TimeKeeper::new(Duration::try_from_secs_f64(time).ok()?);
    let mut depth = 1;
    let mut result = Vec::new();
    while depth <= MAX_MOVE {
        let Some(res) = search_root(&moves, position, -VALUE_INF, VALUE_INF, depth, &mut keeper)
        else {
            break;
        };
        if keeper.expired() {
            break;
        }
        result = res;
        depth += 1;
    }
    // max_by_key returns the last max value, so we need to reverse the iterator.
    if let Some((mv, value, _)) = result.clone().into_iter().rev().max_by_key(|v| v.1) {
        let mut root_moves = Vec::new();
        for (mv, value, line) in result {
            let mut moves = Vec::new();
            for i in 0..line.size {
                moves.push(unsafe { *line.moves.get_unchecked(i).as_ptr() });
            }
            root_moves.push((mv, value, moves));
        }
        Some(SearchInfo {
            mv,
            depth: depth - 1,
            value,
            root_moves,
        })
    } else {
        None
    }
}

const MAX_MOVE: usize = 64;

#[derive(Clone)]
struct Line {
    moves: [MaybeUninit<Move>; MAX_MOVE],
    size: usize,
}

impl Line {
    fn new() -> Self {
        Line {
            moves: unsafe { MaybeUninit::uninit().assume_init() },
            size: 0,
        }
    }
}

fn search_root(
    moves: &MoveList,
    position: &mut Position,
    alpha: Value,
    beta: Value,
    depth: usize,
    keeper: &mut TimeKeeper,
) -> Option<Vec<(Move, Value, Line)>> {
    let mut vec = Vec::new();

    let mut alpha = alpha;

    for i in 0..moves.size {
        if keeper.expired() {
            return None;
        }
        let mut line = Line::new();
        let mv = moves.at(i).mv;
        position.do_move(mv, None);
        let child = search_node(position, -beta, -alpha, depth - 1, keeper, &mut line);
        position.undo_move(mv);
        let ev = -child?;
        vec.push((mv, ev, line));
        if ev > alpha {
            alpha = ev;
        }
        if alpha >= beta {
            break;
        }
    }

    Some(vec)
}

fn search_node(
    position: &mut Position,
    alpha: Value,
    beta: Value,
    depth: usize,
    keeper: &mut TimeKeeper,
    pline: &mut Line,
) -> Option<Value> {
    pline.size = 0;
    // Count the horizon node only once, in qsearch.
    if depth == 0 {
        return qsearch(position, alpha, beta, 0, keeper);
    }
    keeper.visit_node()?;

    let mut line = Line::new();

    let mut bestvalue = -VALUE_INF;
    let mut alpha = alpha;

    let mut picker = MovePicker::new(position);
    let mut move_count = 0;
    loop {
        let mv = picker.next_move(position);
        if let Some(mv) = mv {
            if !position.is_legal(mv) {
                continue;
            }
            move_count += 1;

            position.do_move(mv, None);
            let child = search_node(position, -beta, -alpha, depth - 1, keeper, &mut line);
            position.undo_move(mv);
            let ev = -child?;

            if ev > bestvalue {
                bestvalue = ev;
            }
            if ev > alpha {
                alpha = ev;
                if alpha < beta {
                    unsafe {
                        *pline.moves.get_unchecked_mut(0).as_mut_ptr() = mv;
                    }
                    pline.moves[1..line.size + 1].copy_from_slice(&line.moves[..line.size]);
                    pline.size = line.size + 1;
                }
            }
            if alpha >= beta {
                break;
            }
        } else {
            break;
        }
    }

    Some(if move_count == 0 {
        -VALUE_WIN
    } else {
        bestvalue
    })
}

fn qsearch(
    position: &mut Position,
    alpha: Value,
    beta: Value,
    ply: usize,
    keeper: &mut TimeKeeper,
) -> Option<Value> {
    keeper.visit_node()?;
    if ply >= MAX_PLY {
        return Some(0);
    }

    // In check we must search evasions, even if the static score exceeds beta.
    let mut best = if position.checkers() != 0 {
        -VALUE_INF
    } else {
        eval(position)
    };
    if best >= beta {
        return Some(best);
    }
    let mut alpha = alpha.max(best);
    let mut picker = MovePicker::qsearch();
    while let Some(mv) = picker.next_move(position) {
        if !position.is_legal(mv) {
            continue;
        }
        position.do_move(mv, None);
        let child = qsearch(position, -beta, -alpha, ply + 1, keeper);
        position.undo_move(mv);
        best = best.max(-child?);
        alpha = alpha.max(best);
        if alpha >= beta {
            break;
        }
    }

    // Only a checked position without legal evasions has no candidate score.
    Some(if best == -VALUE_INF { -VALUE_WIN } else { best })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiescence_can_decline_a_losing_capture() {
        let mut position: Position = "8/8/8/8/3k4/2l5/8/1N5K b - 0 0".parse().unwrap();
        let expected = eval(&position);
        let mut keeper = TimeKeeper::new(Duration::MAX);
        assert_eq!(
            qsearch(&mut position, -VALUE_INF, VALUE_INF, 0, &mut keeper),
            Some(expected)
        );
        assert!(keeper.nodes > 1);
    }

    #[test]
    fn check_prevents_a_stand_pat_cutoff() {
        let mut position: Position = "3kb3/8/8/8/8/8/8/B2PK3 b - 0 0".parse().unwrap();
        assert_ne!(position.checkers(), 0);
        let beta = eval(&position);
        let mut keeper = TimeKeeper::new(Duration::MAX);
        qsearch(&mut position, -VALUE_INF, beta, 0, &mut keeper).unwrap();
        assert!(keeper.nodes > 1);
    }

    #[test]
    fn checks_time_every_256_nodes() {
        let mut keeper = TimeKeeper::new(Duration::ZERO);
        for _ in 0..2 {
            for _ in 1..256 {
                assert_eq!(keeper.visit_node(), Some(()));
            }
            assert_eq!(keeper.visit_node(), None);
        }
    }

    #[test]
    fn timeout_in_qsearch_restores_position() {
        let mut position: Position = "bngkpgnb/llhhhhll/8/8/8/8/LLHHHHLL/BNGPKGNB b - 0 0"
            .parse()
            .unwrap();
        let original = position.clone();
        let mut keeper = TimeKeeper::new(Duration::ZERO);
        keeper.nodes = 254;
        let result = search_node(
            &mut position,
            -VALUE_INF,
            VALUE_INF,
            1,
            &mut keeper,
            &mut Line::new(),
        );
        assert_eq!(result, None);
        assert_eq!(keeper.nodes, 256);
        assert!(position == original);
    }
}
