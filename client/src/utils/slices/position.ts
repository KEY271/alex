import { createSlice, PayloadAction } from "@reduxjs/toolkit";
import { Game } from "../connect";

// Replace the entire snapshot. Only the server edits the record and cursor.
const positionSlice = createSlice({
    name: "position",
    initialState: null as Game | null,
    reducers: {
        received: (_, action: PayloadAction<Game>) => action.payload
    }
});

export const { received } = positionSlice.actions;
export default positionSlice.reducer;
