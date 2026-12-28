import { configureStore } from "@reduxjs/toolkit";
import { useSelector as rawUseSelector } from "react-redux";
import position from "./slices/position";

export const store = configureStore({ reducer: { position } });
export const useSelector = rawUseSelector.withTypes<ReturnType<typeof store.getState>>();
