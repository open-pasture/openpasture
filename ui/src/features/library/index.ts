// The Land view: everything on record about the farm's ground or a paddock's, now or on any day,
// with a box to ask and search. Its server side is the land library and Firecrawl Alexandria
// (docs/API.md); what the farm holds itself is features/land.

import { lazy } from "react";
import { paddockSheet, search, SETTINGS, settingsSections, sidebars, views } from "../../registry";
import { OutlineSidebar } from "../../shell/Outline";
import { store } from "../../store";
import "../../styles/library.css";
import { score } from "../b/find";
import { lazySection } from "../lazy";
import { hashAt } from "./words";

const landView = () => import("./LandView");
views.register({ id: "land", label: "Land", key: "g", order: 25, icon: "navland", preload: landView, View: lazy(() => landView().then((m) => ({ default: m.LandView }))) });
sidebars.register({ id: "land", Sidebar: OutlineSidebar });

paddockSheet.register({ id: "library", order: 35, Section: lazySection(() => import("./Link").then((m) => m.PaddockLibrary)) });

settingsSections.register({
  id: "library-credits", group: "Farm", label: "Land lookups", order: SETTINGS.land + 1, minRole: "manager",
  about: "What the farm's Firecrawl key may spend looking up this ground, for you and for your agents. At the limit, lookups wait for the next day.",
  Section: lazySection(() => import("./Credits").then((m) => m.LandCredits)),
});

// "/" with a paddock's name: its ground too, after the paddock on the map.
search.register({
  id: "library", order: 25,
  async find(q) {
    const farm = score(q, ["Land", "Whole farm"]) ? [{ label: "The farm's land", kind: "land", run: () => void (location.hash = hashAt({}).slice(1)) }] : [];
    const of = (store.get().state?.paddocks ?? []).filter((p) => score(q, [p.name])).slice(0, 3);
    return [...farm, ...of.map((p) => ({ label: p.name, kind: "land", run: () => void (location.hash = hashAt({ paddock: p.id }).slice(1)) }))];
  },
});
