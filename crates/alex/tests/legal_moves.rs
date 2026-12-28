//! Slow reference generator. Use coordinates and the board after each move,
//! independently of the engine's attack tables, pins and evasion masks.
use alex::{
    eval::HYBRID,
    movegen::{GenType, MoveList},
    movepick::MovePicker,
    position::Position,
    search::search_nodes,
    types::{
        get_from, get_move_type, get_pt, get_to, make_move_drop, make_move_normal,
        make_move_return, make_move_shoot, make_move_supply, move_to_mfen, Move, MoveType, Piece,
        PieceType::{
            self, Archer0, Archer1, Archer2, Arrow, General, Heavy, King, Knight, Light, Prince,
        },
        Side, Square, MOVE_DEMISE, VALUE_WIN,
    },
};
use num_traits::FromPrimitive;
use rand::{seq::SliceRandom, SeedableRng};
use rand_xoshiro::Xoshiro256StarStar;

type Board = [Piece; 64];

fn square(i: usize) -> Square {
    Square::from_usize(i).unwrap()
}

fn enemy_territory(side: Side, index: usize) -> bool {
    match side {
        Side::Black => index / 8 >= 5,
        Side::White => index / 8 <= 2,
    }
}

fn clear_ray(board: &Board, from: usize, to: usize) -> bool {
    let dx = to as i32 % 8 - from as i32 % 8;
    let dy = to as i32 / 8 - from as i32 / 8;
    if from == to || (dx != 0 && dy != 0 && dx.abs() != dy.abs()) {
        return false;
    }
    let stride = dx.signum() + 8 * dy.signum();
    let mut i = from as i32 + stride;
    while i != to as i32 {
        if board[i as usize] != Piece::None {
            return false;
        }
        i += stride;
    }
    true
}

fn can_step(board: &Board, from: usize, to: usize) -> bool {
    let (pt, side) = board[from].split();
    let dx = (from % 8).abs_diff(to % 8);
    let dy = (from / 8).abs_diff(to / 8);
    let forward = if side == Side::Black {
        to > from
    } else {
        to < from
    };
    match pt {
        Light | Heavy => {
            dx == 0
                && forward
                && (dy == 1 || pt == Heavy && dy == 2 && board[(from + to) / 2] == Piece::None)
                || enemy_territory(side, from) && dx == 1 && dy == 0
        }
        King => dx.max(dy) == 1,
        Prince => dy == 1 && (dx == 1 || dx == 0 && forward),
        General => dx + dy == 1 || dx == 1 && dy == 1 && forward,
        Knight => dx * dy == 2,
        Archer0 | Archer1 | Archer2 => dx + dy == 1,
        Arrow | PieceType::None => false,
    }
}

fn safe(board: &Board, side: Side, crown: PieceType) -> bool {
    let Some(to) = board.iter().position(|&p| p == crown.into_piece(side)) else {
        return false;
    };
    !board.iter().enumerate().any(|(from, &piece)| {
        piece != Piece::None
            && piece.side() != side
            && (can_step(board, from, to)
                || matches!(piece.pt(), Archer1 | Archer2) && clear_ray(board, from, to))
    })
}

fn reference(p: &Position, include_optional: bool) -> Vec<Move> {
    let board = &p.grid;
    let side = p.side;
    let count = p.demise[side as usize];
    let (crown, next) = if count == 1 {
        (Prince, King)
    } else {
        (King, Prince)
    };
    let check = !safe(board, side, crown);
    let transfer = count < 2 && board.contains(&next.into_piece(side));
    assert_eq!(check, p.checkers() != 0, "{p}");
    assert_eq!(transfer && safe(board, side, next), p.can_demise(), "{p}");

    let mut moves = Vec::new();
    let mut consider = |mv: Move| {
        // Only occupancy, enemy pieces and the two potential crowns matter for safety.
        let mut after = *board;
        let to = get_to(mv) as usize;
        let from = get_from(mv) as usize;
        match get_move_type(mv) {
            MoveType::Normal => {
                after[to] = after[from];
                after[from] = Piece::None;
            }
            MoveType::Return => after[from] = Piece::None,
            MoveType::Shoot => after[to] = Arrow.into_piece(side),
            MoveType::Drop => after[to] = get_pt(mv).into_piece(side),
            MoveType::Supply => {}
        }
        let keeps_crown_safe = safe(&after, side, crown);
        if keeps_crown_safe {
            moves.push(mv);
        }
        if (include_optional || check || !keeps_crown_safe) && transfer && safe(&after, side, next)
        {
            moves.push(mv | MOVE_DEMISE);
        }
    };

    let hand = |pt| p.count_hand(side, pt);
    for (from, &piece) in board.iter().enumerate() {
        if piece == Piece::None {
            if !enemy_territory(side, from) {
                for pt in [
                    Light, Heavy, General, Knight, Arrow, Archer0, Archer1, Archer2,
                ] {
                    let available = match pt {
                        Archer1 => hand(Archer0) > 0 && hand(Arrow) > 0,
                        Archer2 => hand(Archer0) > 0 && hand(Arrow) >= 2,
                        _ => hand(pt) > 0,
                    };
                    if available {
                        consider(make_move_drop(pt, square(from)));
                    }
                }
            }
            continue;
        }
        if piece.side() != side {
            continue;
        }
        if matches!(piece.pt(), Archer0 | Archer1) && hand(Arrow) > 0 {
            consider(make_move_supply(square(from)));
        }
        for (to, &dest) in board.iter().enumerate() {
            if dest != Piece::None && dest.side() == side {
                if piece.pt() == Arrow
                    && matches!(dest.pt(), Archer0 | Archer1)
                    && clear_ray(board, from, to)
                {
                    consider(make_move_return(square(from), square(to)));
                }
                continue;
            }
            if can_step(board, from, to) {
                consider(make_move_normal(dest.pt(), square(from), square(to)));
            }
            if matches!(piece.pt(), Archer1 | Archer2) && clear_ray(board, from, to) {
                consider(make_move_shoot(dest.pt(), square(from), square(to)));
            }
        }
    }
    moves
}

fn compare(p: &Position) -> Vec<Move> {
    let expected = reference(p, false);
    let mut list = MoveList::new();
    list.generate(p, GenType::Legal);
    let sorted = |moves: &[Move]| {
        let mut names: Vec<_> = moves
            .iter()
            .map(|&m| (move_to_mfen(m, p.side), m))
            .collect();
        names.sort_unstable();
        names
    };
    let actual: Vec<_> = list.slice(0).iter().map(|m| m.mv).collect();
    // Keep duplicates visible even when the distinct legal moves agree.
    assert_eq!(sorted(&actual), sorted(&expected), "{p}");
    let mut playable = reference(p, true);
    if !playable.is_empty() && p.can_demise() {
        playable.push(MOVE_DEMISE);
    }
    assert_eq!(sorted(&p.playable_moves()), sorted(&playable), "{p}");
    expected
}

#[test]
fn pseudo_legal_move_constraints() {
    for (mfen, name) in [
        ("k7/8/8/8/4H3/8/8/4K3 b - 0 0", "E4E2"),
        ("k7/8/8/4h3/8/8/8/4K3 w - 0 0", "E5E7"),
        ("k7/8/8/8/8/8/8/4K3 b H 0 0", "E6H"),
        ("k7/8/8/8/8/8/8/4K3 w h 0 0", "E3h"),
        ("k7/8/8/8/8/8/8/4K3 b - 0 0", "D"),
        ("k2b4/8/8/8/8/8/8/3PK3 b - 0 0", "D"),
    ] {
        let p: Position = mfen.parse().unwrap();
        assert!(
            !p.is_pseudo_legal(p.read_move(name.into()).unwrap()),
            "{mfen} {name}"
        );
    }
}

#[test]
fn transfer_releases_the_mating_knight_outside_check() {
    let mut p: Position = "k3b3/3N4/1G2N3/8/8/8/8/3PK3 b - 0 0".parse().unwrap();
    let original = p.clone();
    assert_eq!(p.checkers(), 0);
    let mate = p.read_move("E6C7D".into()).unwrap();
    let moves = compare(&p);
    assert!(moves.contains(&mate));
    assert!(!moves.contains(&(mate & !MOVE_DEMISE)));

    let info = search_nodes(&mut p, 2000, &HYBRID).unwrap();
    assert_eq!((info.mv, info.value), (mate, VALUE_WIN));
    // Undo can reorder the two knights in the internal piece list.
    assert_eq!(p.to_string(), original.to_string());
    assert_eq!(p.zobrist_key(), original.zobrist_key());
    assert_eq!(compare(&p), moves);
    p.do_move(mate, None);
    assert_ne!(p.checkers(), 0);
    assert!(compare(&p).is_empty());
}

#[test]
fn both_pickers_include_captures_requiring_a_transfer() {
    let p: Position = "k3b3/2l5/1G2N3/8/8/8/8/3PK3 b - 0 0".parse().unwrap();
    let capture = p.read_move("E6C7D".into()).unwrap();
    assert!(compare(&p).contains(&capture));
    for mut picker in [MovePicker::new(&p), MovePicker::qsearch()] {
        let moves: Vec<_> = std::iter::from_fn(|| picker.next_move(&p)).collect();
        assert_eq!(moves.iter().filter(|&&mv| mv == capture).count(), 1);
        assert!(!moves.contains(&(capture & !MOVE_DEMISE)));
    }
}

#[test]
fn transfer_safety_depends_on_the_final_board() {
    for (mfen, valid, invalid) in [
        // E2 was shielding the old king. Moving to D2 blocks the other archer.
        ("k2bb3/8/8/8/8/8/4G3/3PK3 b - 0 0", "E2D2D", "E2F2D"),
        // Both royals are attacked. Move, interpose or shoot to protect the prince.
        ("1k1bb3/8/8/8/8/8/8/B2PK3 b L 0 0", "D1C2D", "D1D2D"),
        ("1k1bb3/8/8/8/8/8/8/B2PK3 b L 0 0", "D2LD", "E2LD"),
        ("1k1bb3/8/8/8/8/8/8/B2PK3 b L 0 0", "A1D4SD", "A1C3SD"),
        ("1k1bb3/8/8/B7/8/8/8/3PK3 b - 0 0", "A5D8SD", "A5B5SD"),
        // A short-range attacker is captured, or a heavy infantry jump blocked.
        ("k3b3/8/8/8/8/8/3lG3/3PK3 b - 0 0", "E2D2D", "E2F2D"),
        ("k3b3/8/8/8/8/3h4/8/3PK3 b L 0 0", "D2LD", "E2LD"),
        // Return the crown to the king.
        ("k2bb3/8/8/8/8/8/8/3KP3 b - 1 0", "D1C2D", "D1D2D"),
    ] {
        let mut p: Position = mfen.parse().unwrap();
        assert!(!p.can_demise());
        let moves = compare(&p);
        let mv = p.read_move(valid.into()).unwrap();
        assert!(p.is_pseudo_legal(mv));
        assert!(moves.contains(&mv), "{mfen} {valid}");
        assert!(
            !moves.contains(&p.read_move(invalid.into()).unwrap()),
            "{mfen} {invalid}"
        );
        let side = p.side;
        p.do_move(mv, None);
        assert!(!p.is_attacked(p.crown_sq(side), side));
        p.undo_move(mv);
        assert_eq!(p.to_string(), mfen);
    }
}

#[test]
fn checks_pins_transfers_and_archers() {
    for mfen in [
        "k3b3/8/8/8/8/8/A3R3/3PK3 b - 0 0",
        "k7/8/8/8/8/6n1/8/3PK3 b - 0 0",
        "k2bb3/8/8/8/8/8/4N3/3PK3 b - 0 0",
        "k2b4/8/8/8/8/8/3N4/3PK3 b - 1 0",
        "k3b3/8/8/8/8/8/4N3/3PK3 b - 2 0",
        "k7/8/8/8/8/8/4l3/4K3 b - 0 0",
        "k7/8/8/8/8/5n2/4b3/4K3 b - 0 0",
        "3kp3/4H3/8/8/8/8/8/K7 w - 0 1",
        "3k4/8/8/8/8/4h3/8/B2PK3 b RAL 0 0",
        "3kb3/8/8/8/8/8/8/B2PK3 b RAL 0 0",
        "k7/8/8/8/8/8/8/B2PK3 b - 0 0",
        "k7/8/8/8/8/8/8/b2PK3 b - 0 0",
        "3k4/8/8/8/8/8/R7/B3K3 b R2A 0 0",
        "3k4/8/8/8/8/8/4R3/4K2A b R 2 0",
    ] {
        compare(&mfen.parse().unwrap());
    }
}

#[test]
fn random_play_from_reference_moves() {
    let mut rng = Xoshiro256StarStar::seed_from_u64(41);
    for _ in 0..32 {
        let mut p: Position = "bngkpgnb/llhhhhll/8/8/8/8/LLHHHHLL/BNGPKGNB b - 0 0"
            .parse()
            .unwrap();
        for _ in 0..128 {
            let moves = compare(&p);
            let Some(&mv) = moves.choose(&mut rng) else {
                break;
            };
            p.do_move(mv, None);
        }
    }
}
