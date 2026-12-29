import { useState } from "react";
import { Game } from "../utils/connect";

type Props = {
    game: Game;
    seek: (index: number) => void;
    disabled: boolean;
};

const MAX_SCORE = 3000;
const signed = (n: number | null) => (n == null ? "—" : (n > 0 ? "+" : "") + n);

export default function EvaluationGraph({ game: { current, evaluations }, seek, disabled }: Props) {
    const [hover, setHover] = useState<number | null>(null);
    const [showStatic, setShowStatic] = useState(false);
    const series = [
        { key: "static_value", color: "#1d4ed8", radius: 3 },
        { key: "search_value", color: "#c2410c", radius: 4 },
        { key: "analysis_value", color: "#047857", radius: 3 }
    ] as const;
    const visible = series.filter(({ key }) => showStatic || key !== "static_value");
    const last = evaluations.length - 1;
    const index = !disabled && hover !== null && hover <= last ? hover : current;
    const { static_value, search_value, analysis_value } = evaluations[index];
    const peak = evaluations.reduce((max, e) => Math.max(max, ...visible.map(({ key }) => Math.abs(e[key] ?? 0))), 100);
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
                <span className="text-orange-700">● 対局 {signed(search_value)}</span>
                <span className="text-emerald-700">● 解析・検討 {signed(analysis_value)}</span>
                <label className="flex items-center gap-1 text-blue-700">
                    <input type="checkbox" checked={showStatic} onChange={(e) => setShowStatic(e.target.checked)} />
                    静的評価 {showStatic && signed(static_value)}
                </label>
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
                        {visible.map(({ key, color, radius }) => {
                            const points = evaluations.flatMap((score, i) => {
                                const value = score[key];
                                return value == null ? [] : [{ i, value }];
                            });
                            return (
                                <g key={key}>
                                    <svg viewBox="0 0 100 100" preserveAspectRatio="none" overflow="visible">
                                        <polyline
                                            points={points.map(({ i, value }) => x(i) + "," + y(value)).join(" ")}
                                            fill="none"
                                            stroke={color}
                                            strokeWidth="2"
                                            strokeLinejoin="round"
                                            vectorEffect="non-scaling-stroke"
                                        />
                                    </svg>
                                    {points.map(
                                        ({ i, value }) =>
                                            (key !== "static_value" || i === index || Math.abs(value) > MAX_SCORE) && (
                                                <circle
                                                    key={i}
                                                    cx={x(i) + "%"}
                                                    cy={y(value) + "%"}
                                                    r={radius}
                                                    fill={color}
                                                    stroke="white"
                                                />
                                            )
                                    )}
                                </g>
                            );
                        })}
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
