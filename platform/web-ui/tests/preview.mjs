import { normalizeProjection } from "../model.mjs";
import { mountWorkspace } from "../ui.mjs";
import { rankingProjection } from "./fixtures.mjs";
mountWorkspace(document.getElementById("app"), normalizeProjection(rankingProjection()), {fixture:true});
