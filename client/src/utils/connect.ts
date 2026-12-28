export type Game = {
    mfen: string;
    startpos: string;
    moves: string[];
    evaluations: { static_value: number; search_value: number | null }[];
    current: number;
    revision: number;
    legal: string[];
    check: boolean;
    repetition: string | null;
};

export type Analysis = {
    mfen: string;
    depth: number;
    seldepth: number;
    nodes: number;
    nps: number;
    elapsed_ms: number;
    hashfull: number;
    value: number;
    pv: string[];
};

export class Conflict extends Error {}

export async function request<T>(endpoint: string, body?: object, signal?: AbortSignal): Promise<T> {
    const response = await fetch(
        "/api/" + endpoint,
        body
            ? {
                  method: "POST",
                  signal,
                  headers: { "Content-Type": "application/json" },
                  body: JSON.stringify(body)
              }
            : { cache: "no-store" }
    );
    if (response.status === 409) throw new Conflict(await response.text());
    if (!response.ok) throw new Error((await response.text()) || "サーバーに接続できません。");
    return response.json();
}
