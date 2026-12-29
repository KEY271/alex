import { useState } from "react";
import { Game } from "../utils/connect";

type Props = {
    game: Game;
    seek: (index: number) => void;
    disabled: boolean;
};

const MAX_SCORE = 3000;
const signed = (n: number) => (n > 0 ? "+" : "") + n;

export default function EvaluationGraph({ game: { current, evaluations }, seek, disabled }: Props) {
    const [hover, setHover] = useState<number | null>(null);
    const last = evaluations.length - 1;
    const index = !disabled && hover !== null && hover <= last ? hover : current;
    const { static_value, search_value } = evaluations[index];
    const peak = evaluations.reduce(
        (max, e) => Math.max(max, Math.abs(e.static_value), Math.abs(e.search_value ?? 0)),
        100
    );
    const limit = Math.min(MAX_SCORE, Math.ceil(peak / 100) * 100);
    const x = (i: number) => (last ? (100 * i) / last : 0);
    const y = (score: number) => 50 - (50 * Math.max(-limit, Math.min(limit, score))) / limit;
    const nearest = (e: React.MouseEvent) => {
        const rect = e.currentTarget.getBoundingClientRect();
        return Math.round(last * Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width)));
    };

    return (
        <section className="flex min-h-32 min-w-0 flex-col gap-2 px-2 text-xs tabular-nums" aria-label="評価値グラフ">
            <div className="flex flex-wrap items-center gap-x-3">
                <h2 className="text-sm font-semibold">評価値（先手視点）</h2>
                <span>{index} 手</span>
                <span className="text-blue-800">━ 静的 {signed(static_value)}</span>
                <span className="text-orange-800">● 探索 {search_value === null ? "—" : signed(search_value)}</span>
            </div>
            <div className="relative ml-12 mr-2 mt-1 flex-1">
                <div
                    className="absolute -bottom-2 -left-12 -top-2 flex w-11 flex-col justify-between text-right
                        text-slate-600">
                    <span>+{limit}</span>
                    <span>0</span>
                    <span>−{limit}</span>
                </div>
                <button
                    className="absolute inset-0 block h-full w-full bg-gradient-to-b from-blue-50 to-orange-50
                        enabled:cursor-crosshair"
                    aria-label="評価値グラフから局面を選択"
                    disabled={disabled || !last}
                    onMouseMove={(e) => setHover(nearest(e))}
                    onMouseLeave={() => setHover(null)}
                    onClick={(e) => seek(e.detail ? nearest(e) : index)}>
                    <svg className="h-full w-full overflow-visible" aria-hidden="true">
                        <line x2="100%" y1="50%" y2="50%" stroke="#94a3b8" />
                        <line x1={x(current) + "%"} x2={x(current) + "%"} y2="100%" stroke="#334155" />
                        {index !== current && (
                            <line
                                x1={x(index) + "%"}
                                x2={x(index) + "%"}
                                y2="100%"
                                stroke="#64748b"
                                strokeDasharray="3 3"
                            />
                        )}
                        <svg viewBox="0 0 100 100" preserveAspectRatio="none" overflow="visible">
                            <polyline
                                points={evaluations.map((e, i) => x(i) + "," + y(e.static_value)).join(" ")}
                                fill="none"
                                stroke="#1d4ed8"
                                strokeWidth="2"
                                strokeLinejoin="round"
                                vectorEffect="non-scaling-stroke"
                            />
                        </svg>
                        {evaluations.map(
                            (e, i) =>
                                (i === index || Math.abs(e.static_value) > MAX_SCORE) && (
                                    <circle
                                        key={i}
                                        cx={x(i) + "%"}
                                        cy={y(e.static_value) + "%"}
                                        r={i === index ? 4 : 3}
                                        fill="#1d4ed8"
                                    />
                                )
                        )}
                        {evaluations.map(
                            (e, i) =>
                                e.search_value !== null && (
                                    <circle
                                        key={i}
                                        cx={x(i) + "%"}
                                        cy={y(e.search_value) + "%"}
                                        r="3.5"
                                        fill="#c2410c"
                                        stroke="white"
                                    />
                                )
                        )}
                    </svg>
                </button>
            </div>
            <div className="ml-12 flex justify-between text-slate-600">
                <span>0 手</span>
                {last > 1 && last % 2 === 0 && <span>{Math.round(last / 2)} 手</span>}
                {last > 0 && <span>{last} 手</span>}
            </div>
        </section>
    );
}
