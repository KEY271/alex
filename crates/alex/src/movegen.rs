use std::{cmp::max, mem::MaybeUninit};

use num_traits::FromPrimitive;
use strum::IntoEnumIterator;

use crate::{
    bitboard::KG_BITBOARD,
    change_bit, foreach_bb,
    position::Position,
    types::{
        bit, get_from, get_move_type, get_pt, get_to, is_demise, make_move_drop, make_move_normal,
        make_move_return, make_move_shoot, make_move_supply, Bitboard, ExtMove, Move, MoveType,
        Piece, PieceType, Side, Square, MOVE_DEMISE, RANK_NB,
    },
};

const MAX_MOVE: usize = 520;

pub struct MoveList {
    pub moves: [MaybeUninit<ExtMove>; MAX_MOVE],
    pub size: usize,
}

impl MoveList {
    pub fn new() -> Self {
        unsafe {
            MoveList {
                moves: MaybeUninit::uninit().assume_init(),
                size: 0,
            }
        }
    }

    pub fn push(&mut self, mv: Move) {
        self.moves[self.size].write(ExtMove { mv, score: 0 });
        self.size += 1;
    }

    pub fn at(&self, index: usize) -> &ExtMove {
        unsafe { &*self.moves.get_unchecked(index).as_ptr() }
    }

    pub fn slice(&self, begin: usize) -> &[ExtMove] {
        unsafe {
            std::slice::from_raw_parts(self.moves.get_unchecked(begin).as_ptr(), self.size - begin)
        }
    }

    pub fn slice_mut(&mut self, begin: usize) -> &mut [ExtMove] {
        unsafe {
            std::slice::from_raw_parts_mut(
                self.moves.get_unchecked_mut(begin).as_ptr() as *mut ExtMove,
                self.size - begin,
            )
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum GenType {
    /// Pesudo-legal moves without capturing.
    NonCaptures,
    /// Pesudo-legal moves with capturing.
    Captures,
    /// Pesudo-legal moves with and without capturing.
    All,
    /// Pseudo-legal moves to evade.
    Evasion,
    /// Legal moves.
    Legal,
}

impl MoveList {
    // Only steps and arrow returns vacate an occupied square. Outside
    // check, replace a move that exposes the crown with its transfer
    // variant. The usual legality filter then protects the new crown.
    fn push_vacating(&mut self, position: &Position, mv: Move) {
        let needs_transfer = position.checkers() == 0 && !position.is_legal(mv);
        self.push(
            if needs_transfer && position.transfer_recipient().is_some() {
                mv | MOVE_DEMISE
            } else {
                mv
            },
        );
    }

    /// Generates normal moves.
    fn generate_move_normal(&mut self, position: &Position, target: Bitboard) {
        for pt in PieceType::iter() {
            if pt == PieceType::None {
                continue;
            }
            foreach_bb!(position.pieces_pt_side(pt, position.side), sq, {
                let movable_sq =
                    KG_BITBOARD.movable_sq[pt.into_piece(position.side) as usize][sq as usize];
                foreach_bb!(movable_sq & target, sq2, {
                    self.push_vacating(
                        position,
                        make_move_normal(position.grid[sq2 as usize].split().0, sq, sq2),
                    );
                });
            });
        }
        foreach_bb!(position.heavy_attacks(position.side) & target, sq, {
            let from = if position.side == Side::Black {
                sq as usize - 16
            } else {
                sq as usize + 16
            };
            self.push_vacating(
                position,
                make_move_normal(
                    position.grid[sq as usize].pt(),
                    Square::from_usize(from).unwrap(),
                    sq,
                ),
            );
        });
    }

    /// Generates shoot moves.
    fn generate_move_shoot(&mut self, position: &Position, target: Bitboard) {
        let bb = position.pieces_pt_side(PieceType::Archer1, position.side)
            | position.pieces_pt_side(PieceType::Archer2, position.side);
        foreach_bb!(bb, sq, {
            foreach_bb!(position.arrow_attacks(sq) & target, sq2, {
                self.push(make_move_shoot(
                    position.grid[sq2 as usize].split().0,
                    sq,
                    sq2,
                ));
            });
        });
    }

    /// Generates return moves.
    fn generate_move_return(&mut self, position: &Position) {
        let bb = position.pieces_pt_side(PieceType::Archer0, position.side)
            | position.pieces_pt_side(PieceType::Archer1, position.side);
        foreach_bb!(
            position.pieces_pt_side(PieceType::Arrow, position.side),
            sq,
            {
                foreach_bb!(position.arrow_attacks(sq) & bb, sq2, {
                    self.push_vacating(position, make_move_return(sq, sq2));
                });
            }
        );
    }

    /// Generates drop moves.
    fn generate_move_drop(&mut self, position: &Position, target: Bitboard) {
        let mask = if position.side == Side::Black {
            0x000000FFFFFFFFFF
        } else {
            0xFFFFFFFFFF000000
        };
        let bb = !position.pieces() & mask & target;

        if position.count_hand(position.side, PieceType::Light) != 0 {
            foreach_bb!(bb, sq, { self.push(make_move_drop(PieceType::Light, sq)) });
        }
        if position.count_hand(position.side, PieceType::Heavy) != 0 {
            foreach_bb!(bb, sq, { self.push(make_move_drop(PieceType::Heavy, sq)) });
        }
        if position.count_hand(position.side, PieceType::General) != 0 {
            foreach_bb!(bb, sq, {
                self.push(make_move_drop(PieceType::General, sq))
            });
        }
        if position.count_hand(position.side, PieceType::Knight) != 0 {
            foreach_bb!(bb, sq, { self.push(make_move_drop(PieceType::Knight, sq)) });
        }
        let arrow = position.count_hand(position.side, PieceType::Arrow);
        if arrow != 0 {
            foreach_bb!(bb, sq, { self.push(make_move_drop(PieceType::Arrow, sq)) });
        }
        if position.count_hand(position.side, PieceType::Archer0) != 0 {
            foreach_bb!(bb, sq, {
                self.push(make_move_drop(PieceType::Archer0, sq));
                if arrow >= 1 {
                    self.push(make_move_drop(PieceType::Archer1, sq));
                }
                if arrow >= 2 {
                    self.push(make_move_drop(PieceType::Archer2, sq));
                }
            });
        }
    }

    /// Generates supply.
    fn generate_move_supply(&mut self, position: &Position) {
        if position.count_hand(position.side, PieceType::Arrow) != 0 {
            let bb = position.pieces_pt_side(PieceType::Archer0, position.side)
                | position.pieces_pt_side(PieceType::Archer1, position.side);
            foreach_bb!(bb, sq, {
                self.push(make_move_supply(sq));
            });
        }
    }

    /// Generates moves without capturing.
    fn generate_non_captures(&mut self, position: &Position) {
        let target = !position.pieces();
        self.generate_move_normal(position, target);
        self.generate_move_shoot(position, target);
        self.generate_move_return(position);
        self.generate_move_drop(position, 0xFFFFFFFFFFFFFFFF);
        self.generate_move_supply(position);
    }

    /// Generates moves with capturing.
    fn generate_captures(&mut self, position: &Position) {
        let target = !position.pieces_side(position.side) & position.pieces_side(!position.side);
        self.generate_move_normal(position, target);
        self.generate_move_shoot(position, target);
    }

    /// Generates moves to evade.
    fn generate_evasion(&mut self, position: &Position) {
        if position.transfer_recipient().is_some() {
            let start = self.size;
            self.generate(position, GenType::All);
            for s in self.slice_mut(start) {
                s.mv |= MOVE_DEMISE;
            }
        }

        let crown_sq = position.crown_sq(position.side);
        let mut checkers_count = 0;
        let mut attacks = 0;
        let opp_archer: u64 = position.pieces_pt_side(PieceType::Archer1, !position.side)
            | position.pieces_pt_side(PieceType::Archer2, !position.side);
        foreach_bb!(opp_archer, sq, {
            attacks |= position.arrow_attacks(sq);
        });
        let mut checker = Square::NONE;
        let mut slide_check = false;
        foreach_bb!(position.checkers(), c, {
            checkers_count += 1;
            checker = c;
            let pt = position.grid[c as usize].pt();
            if pt == PieceType::Heavy {
                slide_check = true;
                let x = checker as usize % 8;
                let y1 = checker as usize / 8;
                let y2 = crown_sq as usize / 8;
                if y1.abs_diff(y2) == 1 {
                    if position.side == Side::Black && y2 >= 1 {
                        change_bit!(attacks, (y2 - 1) * RANK_NB + x);
                    }
                    if position.side == Side::White && y2 <= 6 {
                        change_bit!(attacks, (y2 + 1) * RANK_NB + x);
                    }
                }
            }
            if pt == PieceType::Archer1 || pt == PieceType::Archer2 {
                slide_check = true;
                // The crown can capture this archer even during double check.
                attacks |= KG_BITBOARD.line_bb[c as usize][crown_sq as usize] & !(1 << c as usize);
                attacks |= KG_BITBOARD.movable_sq[position.grid[c as usize] as usize][c as usize];
            }
        });
        // Generate captures of a lone checker and interpositions only once,
        // in the general move generators below (which include the crown).
        let mut target = 0;
        if checkers_count == 1 {
            target = 1 << checker as usize;
            if slide_check {
                target |= KG_BITBOARD.between_bb[checker as usize][crown_sq as usize];
            }
        }
        let crown_evasion =
            KG_BITBOARD.movable_sq[position.grid[crown_sq as usize] as usize][crown_sq as usize];
        foreach_bb!(
            crown_evasion & !target & !attacks & !position.pieces_side(position.side),
            sq,
            {
                let cap = position.grid[sq as usize].pt();
                self.push(make_move_normal(cap, crown_sq, sq));
            }
        );

        if target != 0 {
            self.generate_move_normal(position, target);
            self.generate_move_shoot(position, target);
            self.generate_move_drop(position, target);
        }
    }

    fn generate_legal(&mut self, position: &Position) {
        if position.checkers() != 0 {
            self.generate_evasion(position);
        } else {
            self.generate_captures(position);
            self.generate_non_captures(position);
        }
        let mut legal_moves = Vec::new();
        for mv in self.slice(0) {
            if position.is_legal(mv.mv) {
                legal_moves.push(mv.clone());
            }
        }

        self.size = legal_moves.len();

        let moves = self.slice_mut(0);
        for (i, mv) in legal_moves.into_iter().enumerate() {
            moves[i] = mv;
        }
    }

    /// Generates moves.
    pub fn generate(&mut self, position: &Position, gen: GenType) {
        match gen {
            GenType::NonCaptures => self.generate_non_captures(position),
            GenType::Captures => self.generate_captures(position),
            GenType::All => {
                self.generate_captures(position);
                self.generate_non_captures(position);
            }
            GenType::Evasion => self.generate_evasion(position),
            GenType::Legal => self.generate_legal(position),
        }
    }
}

impl Position {
    fn transfer_recipient(&self) -> Option<Square> {
        let side = self.side as usize;
        let recipient = match self.demise[side] {
            0 => PieceType::Prince,
            1 => PieceType::King,
            _ => return None,
        };
        let sq = self.piece_list[side][recipient as usize][0];
        (sq != Square::NONE).then_some(sq)
    }

    /// A standalone D leaves the board unchanged and must be safe immediately.
    pub fn can_demise(&self) -> bool {
        self.transfer_recipient()
            .is_some_and(|sq| !self.is_attacked(sq, self.side))
    }

    /// Include optional transfers omitted by search, for human play and replay.
    pub fn playable_moves(&self) -> Vec<Move> {
        let mut list = MoveList::new();
        list.generate(self, GenType::Legal);
        let mut moves: Vec<_> = list.slice(0).iter().map(|m| m.mv).collect();
        if self.checkers() == 0 && self.transfer_recipient().is_some() {
            // Each move absent from the search list already failed both ways.
            moves.extend(
                list.slice(0)
                    .iter()
                    .filter(|m| !is_demise(m.mv))
                    .map(|m| m.mv | MOVE_DEMISE)
                    .filter(|&mv| self.is_legal(mv)),
            );
        }
        if self.can_demise() && !moves.is_empty() {
            moves.push(MOVE_DEMISE);
        }
        moves
    }

    pub fn is_pseudo_legal(&self, mv: Move) -> bool {
        let typ = get_move_type(mv);
        let to = get_to(mv);
        if mv == MOVE_DEMISE {
            return self.can_demise();
        }
        if is_demise(mv) && self.transfer_recipient().is_none() {
            return false;
        }
        match typ {
            MoveType::Normal => {
                let (pt, side) = self.grid[to as usize].split();
                if pt != PieceType::None && side == self.side {
                    return false;
                }

                let from = get_from(mv);
                let p = self.grid[from as usize];
                if p == Piece::None || p.side() != self.side {
                    return false;
                }
                if p.pt() == PieceType::Heavy
                    && (from as usize).abs_diff(to as usize) == RANK_NB * 2
                {
                    return (to > from) == (self.side == Side::Black)
                        && self.grid[(from as usize + to as usize) / 2] == Piece::None;
                } else if bit(
                    KG_BITBOARD.movable_sq[p as usize][from as usize],
                    to as usize,
                ) != 1
                {
                    return false;
                }
            }
            MoveType::Return => {
                let (pt, side) = self.grid[to as usize].split();
                if !(pt == PieceType::Archer0 || pt == PieceType::Archer1) || side != self.side {
                    return false;
                }

                let from = get_from(mv) as usize;
                let (pt, side) = self.grid[from].split();
                if pt != PieceType::Arrow || side != self.side {
                    return false;
                }

                let x1 = from % RANK_NB;
                let y1 = from / RANK_NB;
                let x2 = to as usize % RANK_NB;
                let y2 = to as usize / RANK_NB;
                let dist = max(x1.abs_diff(x2), y1.abs_diff(y2));
                if x1.abs_diff(x2) != dist && x1 != x2 {
                    return false;
                }
                if y1.abs_diff(y2) != dist && y1 != y2 {
                    return false;
                }
                for i in 1..dist {
                    let x = x1 as isize + (x2 as isize - x1 as isize) / dist as isize * i as isize;
                    let y = y1 as isize + (y2 as isize - y1 as isize) / dist as isize * i as isize;
                    if self.grid[y as usize * RANK_NB + x as usize] != Piece::None {
                        return false;
                    }
                }
            }
            MoveType::Shoot => {
                let (pt, side) = self.grid[to as usize].split();
                if pt != PieceType::None && side == self.side {
                    return false;
                }

                let from = get_from(mv) as usize;
                let (pt, side) = self.grid[from].split();
                if !(pt == PieceType::Archer1 || pt == PieceType::Archer2) || side != self.side {
                    return false;
                }

                let x1 = from % RANK_NB;
                let y1 = from / RANK_NB;
                let x2 = to as usize % RANK_NB;
                let y2 = to as usize / RANK_NB;
                let dist = max(x1.abs_diff(x2), y1.abs_diff(y2));
                if x1.abs_diff(x2) != dist && x1 != x2 {
                    return false;
                }
                if y1.abs_diff(y2) != dist && y1 != y2 {
                    return false;
                }
                for i in 1..dist {
                    let x = x1 as isize + (x2 as isize - x1 as isize) / dist as isize * i as isize;
                    let y = y1 as isize + (y2 as isize - y1 as isize) / dist as isize * i as isize;
                    if self.grid[y as usize * RANK_NB + x as usize] != Piece::None {
                        return false;
                    }
                }
            }
            MoveType::Drop => {
                let pt = get_pt(mv);
                if (self.side == Side::Black && to >= Square::A6)
                    || (self.side == Side::White && to < Square::A4)
                    || matches!(pt, PieceType::None | PieceType::King | PieceType::Prince)
                {
                    return false;
                }
                if pt == PieceType::Archer1 {
                    if self.count_hand(self.side, PieceType::Archer0) == 0
                        || self.count_hand(self.side, PieceType::Arrow) == 0
                    {
                        return false;
                    }
                } else if pt == PieceType::Archer2 {
                    if self.count_hand(self.side, PieceType::Archer0) == 0
                        || self.count_hand(self.side, PieceType::Arrow) <= 1
                    {
                        return false;
                    }
                } else if self.count_hand(self.side, pt) == 0 {
                    return false;
                }

                if self.grid[to as usize] != Piece::None {
                    return false;
                }
            }
            MoveType::Supply => {
                if self.count_hand(self.side, PieceType::Arrow) == 0 {
                    return false;
                }

                let (pt, side) = self.grid[to as usize].split();
                if !(pt == PieceType::Archer0 || pt == PieceType::Archer1) || side != self.side {
                    return false;
                }
            }
        }
        true
    }

    // Test the final position without making a copy of the board or its history.
    // Only a captured enemy disappears. Loaded archers and heavy infantry
    // also need the updated occupancy to detect opened and blocked lines.
    fn transfer_is_safe(&self, mv: Move, mut crown: Square) -> bool {
        let enemy = !self.side;
        let to = get_to(mv);
        let target = 1u64 << to as usize;
        let mut occupied = self.pieces();
        let mut enemies = self.pieces_side(enemy);
        match get_move_type(mv) {
            MoveType::Normal => {
                let from = get_from(mv);
                if from == crown {
                    crown = to;
                }
                occupied = (occupied & !(1u64 << from as usize)) | target;
                enemies &= !target;
            }
            MoveType::Shoot | MoveType::Drop => {
                occupied |= target;
                enemies &= !target;
            }
            MoveType::Return => occupied &= !(1u64 << get_from(mv) as usize),
            MoveType::Supply => {}
        }

        let sq = crown as usize;
        let captured = self.pieces_side(enemy) & !enemies;
        let removed_effect = captured != 0
            && bit(
                KG_BITBOARD.movable_sq[self.grid[to as usize] as usize][to as usize],
                sq,
            ) != 0;
        if self.effects[enemy as usize][sq] > usize::from(removed_effect) {
            return false;
        }
        let heavy = enemies & self.pieces_pt(PieceType::Heavy);
        if bit(KG_BITBOARD.heavy_attacks(heavy, occupied, enemy), sq) != 0 {
            return false;
        }
        let archers =
            enemies & (self.pieces_pt(PieceType::Archer1) | self.pieces_pt(PieceType::Archer2));
        archers & KG_BITBOARD.arrow_attacks(occupied, crown) == 0
    }

    pub fn is_legal(&self, mv: Move) -> bool {
        if mv == MOVE_DEMISE {
            return self.can_demise();
        }
        if is_demise(mv) {
            return self
                .transfer_recipient()
                .is_some_and(|sq| self.transfer_is_safe(mv, sq));
        }
        match get_move_type(mv) {
            MoveType::Normal | MoveType::Return => {
                let from = get_from(mv);
                let to = get_to(mv);
                let demise = self.demise[self.side as usize];
                let (blockers, crown_sq) = if demise % 2 == 0 {
                    (
                        self.blockers_king(),
                        self.piece_list[self.side as usize][PieceType::King as usize][0],
                    )
                } else {
                    (
                        self.blockers_prince(),
                        self.piece_list[self.side as usize][PieceType::Prince as usize][0],
                    )
                };
                if from == crown_sq {
                    !self.is_attacked(to, self.side)
                } else if blockers & (1 << from as usize) != 0 {
                    self.aligned(from, to, crown_sq)
                } else {
                    true
                }
            }
            _ => true,
        }
    }
}
