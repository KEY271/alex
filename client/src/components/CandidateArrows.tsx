import { Analysis } from "../utils/connect";
import { squares } from "../utils/game";

type Point = { x: number; y: number };
type Label = Point & { width: number; text: string };
type Props = { variations: Analysis["variations"]; flipped: boolean };

const pieces: Record<string, string> = {
    L: "歩",
    H: "重",
    G: "将",
    N: "騎",
    R: "矢",
    A: "弓0",
    B: "弓1",
    C: "弓2"
};

// Coordinates are in hundredths of a square.
function center(square: string, flipped: boolean): Point {
    const x = "ABCDEFGH".indexOf(square[0]) * 100 + 50;
    const y = (8 - Number(square[1])) * 100 + 50;
    return flipped ? { x: 800 - x, y: 800 - y } : { x, y };
}

function placeLabel(from: Point, to: Point, drop: boolean, text: string, labels: Label[], tips: Point[]): Label {
    const width = Math.min(96, 14 + [...text].reduce((sum, c) => sum + (/[0-9-]/.test(c) ? 14 : 22), 0));
    // Try the midpoint first, then slide along the shaft or just beside it.
    const fractions = drop ? [0] : [0.5, 0.34, 0.66, 0.2, 0.8];
    let best = { x: 0, y: 0, width, text };
    let cost = Infinity;
    for (const offset of [0, -34, 34, -68, 68]) {
        for (const t of fractions) {
            const x = Math.max(width / 2, Math.min(800 - width / 2, from.x + (to.x - from.x) * t));
            const y = Math.max(17, Math.min(783, from.y + (to.y - from.y) * t + offset));
            const overlap = labels.filter(
                (l) => Math.abs(l.x - x) < (l.width + width) / 2 + 3 && Math.abs(l.y - y) < 34
            ).length;
            const covered = tips.filter((p) => Math.abs(p.x - x) < width / 2 + 8 && Math.abs(p.y - y) < 25).length;
            const score = overlap * 1000 + covered * 100 + Math.abs(offset);
            if (score < cost) {
                best = { x, y, width, text };
                cost = score;
                if (!cost) return best;
            }
        }
    }
    return best;
}

export default function CandidateArrows({ variations, flipped }: Props) {
    const arrows = variations.flatMap(({ mfen, value }, rank) => {
        const [first, second] = squares(mfen);
        if (!first) return [];
        const to = center(second ?? first, flipped);
        const drop = !second;
        const from = drop ? { x: to.x, y: to.y + (to.y < 100 ? 54 : -54) } : center(first, flipped);
        const shot = mfen.includes("S");
        const kind = drop ? pieces[mfen[2].toUpperCase()] : shot ? "射" : "";
        const prefix = (mfen.endsWith("D") ? "譲" : "") + kind;
        const score = rank === 0 ? "最善" : String(value - variations[0].value);
        return [{ mfen, target: second ?? first, from, to, drop, shot, text: prefix ? prefix + " " + score : score }];
    });
    // Fan out converging arrowheads inside their shared destination square.
    for (const target of new Set(arrows.map((a) => a.target))) {
        const group = arrows.filter((a) => a.target === target);
        if (group.length < 2) continue;
        const axis = group.every((a) => a.from.y === a.to.y) ? "y" : "x";
        const spread = Math.min(30, 54 / (group.length - 1));
        group.sort((a, b) => a.from[axis] - b.from[axis]);
        group.forEach(({ to }, i) => {
            to[axis] += spread * (i - (group.length - 1) / 2);
        });
    }
    const tips = arrows.map((a) => a.to);
    const labels: Label[] = [];
    for (const { from, to, drop, text } of arrows) {
        labels.push(placeLabel(from, to, drop, text, labels, tips));
    }
    // Paint shots last without changing the ranking or label placement.
    const layers = [...arrows].sort((a, b) => Number(a.shot) - Number(b.shot));
    return (
        <svg
            viewBox="0 0 800 800"
            aria-hidden="true"
            className="pointer-events-none absolute inset-0 h-full w-full select-none"
            fill="#e01019">
            {layers.map(({ mfen, from, to, shot }) => {
                const dx = to.x - from.x;
                const dy = to.y - from.y;
                const length = Math.hypot(dx, dy);
                const angle = (Math.atan2(dy, dx) * 180) / Math.PI;
                return (
                    <g
                        key={mfen}
                        data-move={mfen}
                        transform={`translate(${to.x} ${to.y}) rotate(${angle})`}
                        stroke="white"
                        strokeWidth="1.5"
                        strokeLinejoin="round">
                        {shot ? (
                            <>
                                <line x1="-25" x2={-length} stroke="#1456cb" strokeWidth="12" strokeDasharray="18 12" />
                                <path d="M 0 0 L -27 -16 V 16 Z" fill="#1456cb" />
                            </>
                        ) : (
                            <path d={`M 0 0 L -27 -16 V -6 H ${-length} V 6 H -27 V 16 Z`} />
                        )}
                    </g>
                );
            })}
            {labels.map(({ x, y, width, text }, i) => (
                <g key={arrows[i].mfen} transform={`translate(${x} ${y})`}>
                    <rect x={-width / 2} y="-15" width={width} height="30" rx="2" fill="white" />
                    <text
                        y="1"
                        fontSize="22"
                        fontWeight="bold"
                        textAnchor="middle"
                        dominantBaseline="central"
                        textLength={width === 96 ? 86 : undefined}
                        lengthAdjust="spacingAndGlyphs">
                        {text}
                    </text>
                </g>
            ))}
        </svg>
    );
}
