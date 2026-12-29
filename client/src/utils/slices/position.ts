import { createSlice, PayloadAction } from "@reduxjs/toolkit";
import { Game } from "../connect";

// Replace the entire snapshot. Only the server edits the record and cursor.
const positionSlice = createSlice({
    name: "position",
    initialState: null as Game | null,
    reducers: {
        received: (_, action: PayloadAction<Game>) => action.payload,
        searched(
            state,
            action: PayloadAction<{ kind: "match" | "analysis" | "review"; value: number; comment?: string }>
        ) {
            if (!state) return;
            const { kind, value } = action.payload;
            const score = state.evaluations[state.current];
            if (kind === "match") score.search_value = value;
            else score.analysis_value = value;
            if (kind === "review" && action.payload.comment) score.comment = action.payload.comment;
        }
    }
});

export const { received, searched } = positionSlice.actions;
export default positionSlice.reducer;
