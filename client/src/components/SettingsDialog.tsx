import { useEffect, useRef, useState } from "react";

export type AnalysisSettings = { mode: "analysis"; time: number | null; multipv: number };
export type MatchSettings = { mode: "match"; time: number | null; black: string; white: string };
export type ReviewSettings = { mode: "review"; time: number; multipv: number };
export type Settings = AnalysisSettings | MatchSettings | ReviewSettings;

type Props = {
    initial: Settings;
    onStart: (settings: Settings) => void;
    onCancel: () => void;
};

export default function SettingsDialog({ initial, onStart, onCancel }: Props) {
    const dialog = useRef<HTMLDialogElement>(null);
    const [settings, setSettings] = useState(initial);
    const [unlimited, setUnlimited] = useState(initial.time === null);
    const [seconds, setSeconds] = useState(String(initial.time ?? 3));
    const match = settings.mode === "match";
    const review = settings.mode === "review";
    const humanOnly = match && settings.black === "人" && settings.white === "人";
    const valid = humanOnly || unlimited || (Number.isFinite(Number(seconds)) && Number(seconds) >= 0.1);
    const field = "rounded border border-slate-400 bg-white px-2 py-1.5 disabled:bg-slate-100 disabled:text-slate-400";

    useEffect(() => {
        dialog.current?.showModal();
    }, []);

    return (
        <dialog
            ref={dialog}
            aria-labelledby="settings-title"
            onCancel={onCancel}
            className="w-96 rounded-xl text-slate-900 shadow-xl backdrop:bg-slate-950/40">
            <form
                className="flex flex-col gap-5 p-6"
                onSubmit={(event) => {
                    event.preventDefault();
                    if (!valid) return;
                    if (review) onStart({ ...settings, time: Number(seconds) });
                    else onStart({ ...settings, time: humanOnly ? initial.time : unlimited ? null : Number(seconds) });
                }}>
                <h2 id="settings-title" className="text-lg font-bold">
                    {match ? "対局設定" : review ? "解析設定" : "検討設定"}
                </h2>
                {match ? (
                    <div className="grid grid-cols-2 gap-4">
                        {(["black", "white"] as const).map((side) => (
                            <label key={side} className="grid gap-1">
                                {side === "black" ? "先手" : "後手"}
                                <select
                                    className={field}
                                    value={settings[side]}
                                    onChange={(e) => setSettings({ ...settings, [side]: e.target.value })}>
                                    <option>人</option>
                                    <option>Alex</option>
                                </select>
                            </label>
                        ))}
                    </div>
                ) : (
                    <label className="flex items-center justify-between">
                        読み筋の数
                        <select
                            className={field}
                            value={settings.multipv}
                            onChange={(e) => setSettings({ ...settings, multipv: Number(e.target.value) })}>
                            {Array.from({ length: 10 }, (_, i) => (
                                <option key={i} value={i + 1}>
                                    {i + 1} 本
                                </option>
                            ))}
                        </select>
                    </label>
                )}
                {!humanOnly && (
                    <fieldset className="space-y-2 border-t border-slate-200 pt-4">
                        <div className="flex items-center justify-between gap-2">
                            <label htmlFor="seconds">
                                {match ? "1手の思考時間の上限" : review ? "1局面の解析時間の上限" : "検討時間の上限"}
                            </label>
                            <span>
                                <input
                                    id="seconds"
                                    className={field + " w-24 text-right"}
                                    type="number"
                                    min="0.1"
                                    step="any"
                                    required
                                    disabled={unlimited}
                                    value={seconds}
                                    onChange={(e) => setSeconds(e.target.value)}
                                />{" "}
                                秒
                            </span>
                        </div>
                        {!review && (
                            <label className="flex items-center gap-2">
                                <input
                                    type="checkbox"
                                    checked={unlimited}
                                    onChange={(e) => setUnlimited(e.target.checked)}
                                />
                                上限なし
                            </label>
                        )}
                        {!valid && (
                            <p role="alert" className="text-sm text-red-700">
                                0.1 秒以上で指定してください。
                            </p>
                        )}
                        <p className="text-sm text-slate-600">
                            {match
                                ? "Alex の思考中に「今すぐ指す」でその時点の最善手を指せます。"
                                : review
                                  ? "開始局面から棋譜の末尾まで順に解析します。解析・検討の評価値を局面ごとに更新し、対局中の評価値は残します。"
                                  : "時間の上限は局面ごとに適用されます。「検討終了」を押すまで、手を指すたびに次の局面を検討します。"}
                        </p>
                    </fieldset>
                )}
                <div className="flex justify-end gap-3">
                    <button
                        type="button"
                        className="rounded border border-slate-300 px-4 py-2 hover:bg-slate-50"
                        onClick={onCancel}>
                        キャンセル
                    </button>
                    <button
                        type="submit"
                        disabled={!valid}
                        className="rounded bg-blue-800 px-4 py-2 text-white enabled:hover:bg-blue-900
                            disabled:bg-slate-400">
                        {match ? "対局開始" : review ? "解析開始" : "検討開始"}
                    </button>
                </div>
            </form>
        </dialog>
    );
}
