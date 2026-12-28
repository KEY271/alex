//! Slow reference generator. Use coordinates and the board after each move,
//! independently of the engine's attack tables, pins and evasion masks.
use alex::{
    movegen::{GenType, MoveList},
    position::Position,
    types::{
        get_from, get_move_type, get_pt, get_to, make_move_drop, make_move_normal,
        make_move_return, make_move_shoot, make_move_supply, move_to_mfen, Move, MoveType, Piece,
        PieceType::{
            self, Archer0, Archer1, Archer2, Arrow, General, Heavy, King, Knight, Light, Prince,
        },
        Side, Square, MOVE_DEMISE,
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

fn reference(p: &Position) -> Vec<Move> {
    let board = &p.grid;
    let side = p.side;
    let count = p.demise[side as usize];
    let (crown, next) = if count == 1 {
        (Prince, King)
    } else {
        (King, Prince)
    };
    let check = !safe(board, side, crown);
    let transfer = count < 2 && safe(board, side, next);
    assert_eq!(check, p.checkers() != 0, "{p}");
    assert_eq!(transfer, p.can_demise(), "{p}");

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
        if safe(&after, side, crown) {
            moves.push(mv);
        }
        if check && transfer && safe(&after, side, next) {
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
    let expected = reference(p);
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
fn checks_pins_transfers_and_archers() {
    for mfen in [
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
