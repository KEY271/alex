export const PieceType = {
    None: 0,
    Light: 1,
    Heavy: 2,
    King: 3,
    Prince: 4,
    General: 5,
    Knight: 6,
    Arrow: 7,
    Archer0: 8,
    Archer1: 9,
    Archer2: 10
} as const;
export type PieceType = (typeof PieceType)[keyof typeof PieceType];

export const Side = {
    None: 0,
    Black: 1,
    White: 2
} as const;
export type Side = (typeof Side)[keyof typeof Side];

export type Piece = [PieceType, Side];

const getPieceType = (c: string) => {
    switch (c) {
        case "L":
        case "l":
            return PieceType.Light;
        case "H":
        case "h":
            return PieceType.Heavy;
        case "K":
        case "k":
            return PieceType.King;
        case "P":
        case "p":
            return PieceType.Prince;
        case "G":
        case "g":
            return PieceType.General;
        case "N":
        case "n":
            return PieceType.Knight;
        case "R":
        case "r":
            return PieceType.Arrow;
        case "A":
        case "a":
            return PieceType.Archer0;
        case "B":
        case "b":
            return PieceType.Archer1;
        case "C":
        case "c":
            return PieceType.Archer2;
    }
    return PieceType.None;
};

export class Position {
    board: Piece[];
    side: Side;
    hand_black: number[];
    hand_white: number[];
    demise: [number, number];

    constructor(mfen: string) {
        this.board = Array(64)
            .fill(0)
            .map(() => [PieceType.None, Side.None]);
        let ix = 0;
        let iy = 7;
        const s = mfen.split(" ");
        if (s.length != 5) {
            throw new Error("invalid mfen.");
        }
        for (const c of s[0]) {
            if (c == "/") {
                if (ix != 8) {
                    throw new Error("invalid row.");
                }
                iy -= 1;
                ix = 0;
                if (iy < 0) {
                    throw new Error("too many rows.");
                }
                continue;
            }
            const i = parseInt(c);
            if (!Number.isNaN(i)) {
                if (1 <= i && i <= 8) {
                    ix += i;
                } else {
                    throw new Error("invalid number.");
                }
                continue;
            }
            const pt = getPieceType(c);
            if (pt == PieceType.None) {
                throw new Error("invalid character.");
            }
            if (c.toUpperCase() == c) {
                this.board[iy * 8 + ix] = [pt, Side.Black];
            } else {
                this.board[iy * 8 + ix] = [pt, Side.White];
            }
            ix += 1;
        }
        if (ix != 8 || iy != 0) {
            throw new Error("invalid rows.");
        }
        if (s[1] == "b") {
            this.side = Side.Black;
        } else if (s[1] == "w") {
            this.side = Side.White;
        } else {
            throw new Error("invalid turn.");
        }

        this.hand_black = Array(11).fill(0);
        this.hand_white = Array(11).fill(0);
        if (s[2] != "-") {
            let i = 0;
            while (i < s[2].length) {
                const c = s[2][i];
                const pt = getPieceType(c);
                if (pt == PieceType.None) {
                    throw new Error("invalid character.");
                }
                i += 1;
                let n = parseInt(s[2][i]);
                if (Number.isNaN(n)) {
                    n = 1;
                } else {
                    i += 1;
                }
                if (c.toUpperCase() == c) {
                    this.hand_black[pt] = n;
                } else {
                    this.hand_white[pt] = n;
                }
            }
        }

        this.demise = [parseInt(s[3]), parseInt(s[4])];
    }
}

export const square = (i: number) => "ABCDEFGH"[i % 8] + (Math.floor(i / 8) + 1);
export const squares = (move: string): string[] => move.match(/[A-H][1-8]/g) ?? [];
export const sideName = (side: Side) => (side === Side.Black ? "先手" : "後手");
export const moveName = (move: string) => (move === "D" ? "譲位" : move.replace(/D$/, " 譲位"));
