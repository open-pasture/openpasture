import { Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type TextareaHTMLAttributes } from "react";
import type { Map as MLMap, MapMouseEvent } from "maplibre-gl";
import { api, type LonLat, type Paddock, type Polygon } from "../api";
import { behindOf, collarLabels, outOf, store, useStore } from "../store";
import { ActionError } from "../shell/ActionError";
import { useAction } from "../store/action";
import { useCan } from "../store/me";
import { nextStaged } from "../store/boundary";
import { drawable, undrawn } from "../store/live";
import { createMap, fitPolys, onLoad } from "../map/base";
import { addFarmLayers, addTopSlot, Labels, paddockLabels, setBoundary, setEscapes, setPaddocks } from "../map/layers";
import { roughAxis, snapAxis, SweepView } from "../map/sweep";
import { inside } from "../geo";
import { Animals } from "../map/animals";
import { createDraw, current, currentGeometry, editPolygon, editShape, shapeError, type Draw, type DrawGeometry, type DrawKind } from "../map/draw";
import { mountOverlay, overlayCtx, overlays, Rings, type MapHost, type OverlayHandle } from "../map/overlays";
import { DRAW_ORDER, startDrawing, tools, type ToolCtx, type ToolItem } from "../map/tools";
import { DrawHint } from "../map/DrawHint";
import { LayersMenu } from "../map/LayersMenu";
import { interleave, PADDOCK_SHEET, paddockSheet, sectionNodes, useSections, views } from "../registry";
import { Button, Input, Menu, Sheet } from "../ui";
import { useUnits } from "../units";
import { attempt, typing, useKey, useNow } from "../util";
import { LandKeyCard } from "../features/land/Key";
import { View3D } from "../features/land/View3D";
import { MoveHere } from "../features/b/MoveHere";
import { PaddockCopy } from "../features/c/PaddockSections";
import { pageHash, pageKeys } from "../features/k-animals/herd";
import { movesAt, paddockWord, whereabouts } from "../shell/where";
import { isPhone, touchUI, usePhone } from "../features/m/phone";
import { pickAnimal } from "../features/m/select";
import { picked } from "../store/m";
import { HerdPanel } from "./HerdPanel";
import { mapWord } from "../sim";
import { mapAsk, mapState } from "../shell/bus";
import { HomeCard } from "../shell/Home";
import { panes, showing, togglePane } from "../shell/panes";
import { WeatherChip } from "../features/b/FarmWeather";

type Mode =
  | { k: "idle" }
  | { k: "tool"; id: string }
  | { k: "change"; decisionId: string }
  // A paddock's shape, or one an overlay handed over (a map feature), saved by `save`.
  | { k: "reshape"; save: (g: DrawGeometry) => Promise<unknown> };

// The side sheet: a paddock's, or content an overlay opened.
type SheetState = { k: "paddock"; id: string; act?: boolean } | { k: "node"; node: ReactNode };

export function MapView() {
  const state = useStore((s) => s.state)!;
  const herdId = useStore((s) => s.herdId);
  const collars = useStore((s) => s.collars);
  const animalList = useStore((s) => s.animals);
  const bstat = useStore((s) => (s.herdId ? s.boundary[s.herdId] : undefined));
  const decisions = useStore((s) => s.decisions);

  const el = useRef<HTMLDivElement>(null);
  const [map, setMap] = useState<MLMap>();
  const animals = useRef<Animals>(null);
  const labels = useRef<Labels>(null);
  const sweep = useRef<SweepView>(null);
  // Per move: the rough axis and the ground held, fixed when the move is first seen.
  const moveSeen = useRef<{ id: string; rough?: [number, number]; ground: Polygon[] }>(undefined);
  const draw = useRef<Draw>(null);
  const host = useRef<MapHost>(null);
  const [mode, setMode] = useState<Mode>({ k: "idle" });
  const modeRef = useRef(mode);
  modeRef.current = mode;
  const [sheet, setSheet] = useState<SheetState>();
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string>();

  const herd = state.herds.find((h) => h.id === herdId);
  const proposed = decisions.find((d) => d.status === "proposed");
  const proposedPad = proposed?.to_paddock_id;

  // Tools this reader may use for this herd, bar tools and the draw group.
  const allTools = tools.use();
  const herdCollars = useMemo(() => collars.filter((c) => c.herd_id === herdId), [collars, herdId]);
  const tctx: ToolCtx = { state, herdId, herd, collars: herdCollars };
  const shown = allTools.filter((t) => !t.when || t.when(tctx));
  const shownKey = shown.map((t) => t.id).join();

  const mounted = useRef<OverlayHandle[]>([]);
  // Overlays hear about a new herd or farm record.
  useEffect(() => {
    mounted.current.forEach((h) => h.update?.());
  }, [map, herdId, state]);

  // the map, once
  useEffect(() => {
    const m = createMap(el.current!, { center: state.farm!.center, zoom: 16 });
    onLoad(m, () => {
      addFarmLayers(m);
      sweep.current = new SweepView(m);
      animals.current = new Animals(m, (id) => collarLabels().get(id));
      addTopSlot(m);
      labels.current = new Labels(m);
      draw.current = createDraw(m);
      const rings = new Rings(m);
      rings.onChange = () => refocus.current();
      host.current = {
        map: m,
        rings,
        herdId: () => store.get().herdId,
        openSheet: (node) => setSheet(node === null ? undefined : { k: "node", node }),
        reshape: (g, kind, save) => startReshape.current(g, kind, save),
      };
      mounted.current = overlays.list().map((o) => mountOverlay(host.current!, o));
      fitPolys(m, store.get().state?.paddocks.map((p) => p.geometry) ?? [], roomFor(m.getContainer()));
      setMap(m);
    });
    // An animal opens its page once there is a Herd view to open it in. On a touch screen a tap
    // picks it instead (M), and a fingertip near it counts.
    const TAP_PX = 20;
    const animalAt = (e: MapMouseEvent) => {
      if (!m.getLayer("animals")) return undefined;
      if (!touchUI()) return views.has("herd") ? m.queryRenderedFeatures(e.point, { layers: ["animals"] })[0] : undefined;
      const { x, y } = e.point;
      const near = m.queryRenderedFeatures([[x - TAP_PX, y - TAP_PX], [x + TAP_PX, y + TAP_PX]], { layers: ["animals"] });
      const d = (f: GeoJSON.Feature) => {
        const p = m.project((f.geometry as GeoJSON.Point).coordinates as [number, number]);
        return (p.x - x) ** 2 + (p.y - y) ** 2;
      };
      return near.sort((a, b) => d(a) - d(b))[0];
    };
    // A tap that only let go of the picked animal doesn't open the paddock under it too.
    let unpicked = false;
    m.on("click", (e) => {
      if (modeRef.current.k !== "idle") return;
      if (touchUI()) {
        const tapped = animalAt(e)?.properties?.id as string | undefined;
        unpicked = !tapped && !!picked.get();
        // Its name by it, as hovering shows it with a mouse.
        hoverRef.current(tapped);
        return pickAnimal(tapped ?? null);
      }
      const id = animalAt(e)?.properties?.id as string | undefined;
      const c = id ? store.get().collars.find((x) => x.id === id) : undefined;
      if (!c) return;
      // This animal's page, not another herd's with the same tag.
      const animals = store.get().animals;
      location.hash = pageHash(pageKeys(animals)(animals.find((a) => a.id === c.animal_id || a.collar_id === c.id), c));
    });
    // Hovering an animal rings it and shows its name; nothing is labelled otherwise.
    m.on("mousemove", (e) => {
      if (modeRef.current.k !== "idle" || !m.getLayer("animals")) return;
      const id = m.queryRenderedFeatures(e.point, { layers: ["animals"] })[0]?.properties?.id as string | undefined;
      if (id !== hovered.current) hoverRef.current(id);
    });
    m.on("mouseout", () => hovered.current && hoverRef.current(undefined));
    let overAnimal = false;
    m.on("mousemove", (e) => {
      if (!views.has("herd") || modeRef.current.k !== "idle") return;
      const was = overAnimal;
      overAnimal = !!animalAt(e);
      if (overAnimal) m.getCanvas().style.cursor = "pointer";
      else if (was) m.getCanvas().style.cursor = ""; // a paddock under it sets its own, after this
    });
    let hover: number | undefined;
    m.on("mousemove", "paddocks-fill", (e: MapMouseEvent & { features?: GeoJSON.Feature[] }) => {
      if (modeRef.current.k !== "idle") return;
      const f = e.features?.[0];
      if (hover !== undefined) m.setFeatureState({ source: "paddocks", id: hover }, { hover: false });
      hover = f?.id as number | undefined;
      if (hover !== undefined) m.setFeatureState({ source: "paddocks", id: hover }, { hover: true });
      m.getCanvas().style.cursor = "pointer";
      // The desktop sidebar lights the same paddock.
      const pid = f?.properties?.id as string | undefined;
      if (mapState.get().hoverPaddock !== pid) mapState.patch({ hoverPaddock: pid });
    });
    m.on("mouseleave", "paddocks-fill", () => {
      if (hover !== undefined) m.setFeatureState({ source: "paddocks", id: hover }, { hover: false });
      hover = undefined;
      m.getCanvas().style.cursor = "";
      mapState.patch({ hoverPaddock: undefined });
    });
    m.on("click", "paddocks-fill", (e: MapMouseEvent & { features?: GeoJSON.Feature[] }) => {
      if (modeRef.current.k !== "idle" || animalAt(e) || unpicked) return;
      const id = e.features?.[0]?.properties?.id as string | undefined;
      if (id) setSheet({ k: "paddock", id });
    });
    return () => {
      mounted.current.forEach((h) => h.destroy());
      mounted.current = [];
      animals.current?.destroy();
      sweep.current?.destroy();
      m.remove();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // paddocks and labels, each with its size and what is going on in it
  const word = usePaddockWords();
  const units = useUnits();
  const subs = state.paddocks.map((p) => `${units.area(p.area_ha)}, ${word(p)}`);
  useEffect(() => {
    if (!map) return;
    setPaddocks(map, state.paddocks);
    labels.current?.set(paddockLabels(state.paddocks, herd?.paddock_id, proposedPad, (p) => subs[state.paddocks.indexOf(p)]));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [map, state.paddocks, herd?.paddock_id, proposedPad, subs.join("|")]);

  // boundaries. While a move sweeps, the target shows dashed and the active line glides
  // toward it one step at a time; when they meet the dashed line goes.
  const move = bstat?.move;
  const sweeping = move?.status === "sweeping";
  const shownHerd = useRef<string>(undefined);
  const restingActive = useRef<Polygon>(undefined);
  useEffect(() => {
    if (!map) return;
    const sameHerd = shownHerd.current === herdId;
    shownHerd.current = herdId;
    const act = bstat?.active?.geometry;
    let axis: [number, number] | undefined;
    let ground: Polygon[] = [];
    if (sweeping && move) {
      if (moveSeen.current?.id !== move.id) {
        const herdPts = store.get().collars
          .filter((c) => c.herd_id === herdId && c.last_fix && !move.stragglers.includes(c.id))
          .map((c) => animals.current?.where(c.id) ?? c.last_fix!.point);
        // What the herd held when the move began: the boundary before it, else its paddocks.
        const before = restingActive.current;
        const ground = before && herdPts.some((q) => inside(q, before))
          ? [before]
          : state.paddocks.filter((p) => herdPts.some((q) => inside(q, p.geometry))).map((p) => p.geometry);
        moveSeen.current = { id: move.id, rough: roughAxis(herdPts, move.target), ground };
      }
      const seen = moveSeen.current!;
      axis = move.direction ?? (seen.rough && act ? snapAxis(act, seen.rough) : seen.rough);
      ground = seen.ground;
    }
    if (!sweeping) restingActive.current = sameHerd ? act : undefined;
    sweep.current?.set({ active: act, target: sweeping ? move?.target : undefined, axis, ground }, sameHerd);
    animals.current?.showTrails(sweeping);
    // The next staged move, not the last: a schedule stages days ahead (its rail shows those).
    setBoundary(map, "pending", nextStaged(bstat)?.geometry);
    setBoundary(map, "proposed", mode.k === "change" ? undefined : bstat?.proposed?.geometry);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [map, bstat, mode.k, herdId, sweeping, move?.id]);

  const out = outOf(bstat);
  const penKey = out.map((e) => `${e.id}:${e.version}`).join();
  useEffect(() => {
    if (map) setEscapes(map, out.flatMap((e) => (e.geometry ? [e.geometry] : [])));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [map, penKey]);

  // Left behind by a move, or out on their own boundary: marked the same.
  const stragglers = [...new Set([...behindOf(move, collars), ...out.map((e) => e.collar_id)])];
  const stragglerKey = stragglers.join();
  useEffect(() => {
    if (map) animals.current?.stragglers(stragglers);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [map, stragglerKey]);

  // In a big herd trails follow the animals that matter now: rung by an overlay (alerts), hovered.
  const hovered = useRef<string>(undefined);
  const refocus = useRef(() => {});
  refocus.current = () => animals.current?.focus([...(host.current?.rings.ids() ?? []), ...(hovered.current ? [hovered.current] : [])]);
  const hover = (id?: string) => {
    hovered.current = id;
    animals.current?.highlight(id);
    refocus.current();
  };
  const hoverRef = useRef(hover);
  hoverRef.current = hover;

  const flyTo = (ids: string[]) => {
    const pts = ids.map((id) => animals.current?.where(id)).filter((p): p is LonLat => !!p);
    if (!map || !pts.length) return;
    if (pts.length === 1) return void map.easeTo({ center: pts[0], duration: 700 });
    const lon = pts.map((p) => p[0]), lat = pts.map((p) => p[1]);
    map.fitBounds([[Math.min(...lon), Math.min(...lat)], [Math.max(...lon), Math.max(...lat)]], { padding: 120, maxZoom: map.getZoom(), duration: 700 });
  };

  // animals: membership from the collar list (parked collars and removed animals are not
  // drawn), motion from live positions
  const drawn = useMemo(() => drawable(collars, animalList), [collars, animalList]);
  const hidden = useMemo(() => undrawn(collars, animalList), [collars, animalList]);
  const hiddenRef = useRef(hidden);
  hiddenRef.current = hidden;
  const drawnKey = drawn.map((c) => c.id).join();
  useEffect(() => {
    if (!map || !animals.current) return;
    animals.current.set(drawn.map((c) => ({ id: c.id, point: c.last_fix!.point, state: c.state, herd: c.herd_id })));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [map, drawnKey]);
  useEffect(() => store.onPositions((items, herdId) => {
    const hide = hiddenRef.current;
    animals.current?.moveMany(items.filter((it) => !hide.has(it.collar_id)).map((it) => ({ id: it.collar_id, point: it.fix.point, state: it.state, herd: herdId })));
  }), []);

  const cancel = useCallback(() => {
    const cur = modeRef.current;
    if (cur.k === "tool") host.current?.rings.set(`tool:${cur.id}`, []);
    draw.current?.clear();
    draw.current?.setMode("static");
    setErr(undefined);
    setMode({ k: "idle" });
  }, []);

  // Picked before the map was up: it starts as soon as it is.
  const wanted = useRef<ToolItem>(undefined);
  const begin = useCallback((t: ToolItem) => {
    wanted.current = draw.current ? undefined : t;
    if (!draw.current) return;
    setSheet(undefined);
    // Drawing from this click on: the tool's own code takes over what is drawn when it is there.
    if (t.mode) startDrawing(draw.current, t.mode);
    setMode({ k: "tool", id: t.id });
  }, []);

  useEffect(() => {
    if (map && wanted.current) begin(wanted.current);
  }, [map, begin]);

  // The tools' code, once the map is up, so a picked tool is there at once.
  useEffect(() => {
    if (map) shown.forEach((t) => void t.Tool.preload?.().catch(() => {})); // offline: picking it tries again
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [map, shownKey]);

  const change = useCallback(() => {
    const d = store.get().decisions.find((x) => x.status === "proposed");
    if (!d?.geometry || !draw.current) return;
    if (editPolygon(draw.current, d.geometry, "boundary") === undefined) return;
    setMode({ k: "change", decisionId: d.id });
  }, []);

  const reshapeShape = (g: DrawGeometry, kind: DrawKind, save: (g: DrawGeometry) => Promise<unknown>) => {
    if (!draw.current || modeRef.current.k !== "idle") return;
    if (editShape(draw.current, g, kind) === undefined) return;
    setSheet(undefined);
    setErr(undefined);
    setMode({ k: "reshape", save });
  };
  const startReshape = useRef(reshapeShape);
  startReshape.current = reshapeShape;
  const reshape = (p: Paddock) => reshapeShape(p.geometry, "paddock", (g) => api.updatePaddock(p.id, { geometry: g as Polygon }));

  // Saving an edited shape: a changed proposal or a reshaped paddock. Tools save their own.
  const commit = async () => {
    const g = draw.current ? (mode.k === "reshape" ? currentGeometry(draw.current) : current(draw.current)) : undefined;
    if (!g) return;
    const bad = g.type === "Polygon" ? shapeError(g as Polygon) : undefined;
    if (bad) return setErr(bad);
    setBusy(true);
    setErr(undefined);
    try {
      if (mode.k === "change") await api.respond(mode.decisionId, { action: "modify", geometry: g as Polygon });
      else if (mode.k === "reshape") await mode.save(g);
      cancel();
      await store.refresh();
    } catch (e) {
      setErr((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  useKey((e) => {
    if (e.key === "Escape" && modeRef.current.k !== "idle") return cancel();
    if (typing(e) || modeRef.current.k !== "idle") return;
    const t = shown.find((t) => t.key === e.key);
    if (t) begin(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [shownKey, begin, cancel]);

  const focusCollar = (id: string) => {
    const p = animals.current?.where(id);
    pickAnimal(id);
    if (p && map) map.easeTo({ center: p, duration: 600 });
  };
  const focusCollars = (ids: string[]) => {
    pickAnimal(ids.length === 1 ? ids[0] : null);
    flyTo(ids);
  };

  // On the desktop the herd panel and the paddock list sit outside this view and ask through the
  // shell's bus; an ask made before the map loaded waits for it.
  const asked = mapAsk.use((v) => v);
  const litPaddock = useRef<number>(undefined);
  useEffect(() => {
    if (!map || !asked) return;
    const a = asked.ask;
    mapAsk.set(null);
    if (a.k === "paddock") {
      const p = store.get().state?.paddocks.find((x) => x.id === a.id);
      if (!p || modeRef.current.k !== "idle") return;
      setSheet({ k: "paddock", id: p.id, act: a.act });
      if (!a.still) fitPolys(map, [p.geometry], isPhone() ? { top: 72, bottom: 220, left: 40, right: 40 } : { ...roomFor(map.getContainer()), right: 340 }, true);
    } else if (a.k === "collar") focusCollar(a.id);
    else if (a.k === "collars") focusCollars(a.ids);
    else if (a.k === "hover") hover(a.id);
    else if (a.k === "hoverPaddock") {
      // Feature ids are the paddocks' places in the list, from 1 (map/layers.ts).
      const i = store.get().state?.paddocks.findIndex((p) => p.id === a.id) ?? -1;
      if (litPaddock.current !== undefined) map.setFeatureState({ source: "paddocks", id: litPaddock.current }, { hover: false });
      litPaddock.current = i >= 0 ? i + 1 : undefined;
      if (litPaddock.current !== undefined) map.setFeatureState({ source: "paddocks", id: litPaddock.current }, { hover: true });
    }
    else if (a.k === "change") change();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [map, asked]);
  useEffect(() => {
    mapState.patch({ on: true });
    return () => mapState.set({ on: false, changing: false, drawing: false });
  }, []);
  useEffect(() => mapState.patch({ changing: mode.k === "change", drawing: mode.k !== "idle" }), [mode.k]);
  useEffect(() => mapState.patch({ paddock: sheet?.k === "paddock" ? sheet.id : undefined }), [sheet]);

  const sheetPad = sheet?.k === "paddock" ? state.paddocks.find((p) => p.id === sheet.id) : undefined;
  const simWord = mapWord(collars, herdId);
  const active = mode.k === "tool" ? shown.find((t) => t.id === mode.id) : undefined;
  // One context per tool run, so a tool's effects don't re-run on every render.
  const activeCtx = useMemo(() => (active && host.current ? overlayCtx(host.current, `tool:${active.id}`) : undefined), [active?.id, map]); // eslint-disable-line react-hooks/exhaustive-deps
  // On a phone the bar is Boundary and Draw; the other bar tools join the Draw menu (M).
  const phone = usePhone();
  const folded = (t: ToolItem) => phone && t.group === "bar" && t.id !== "boundary";
  const bar = shown.filter((t) => t.group === "bar" && !folded(t));
  const drawGroup = [...shown.filter(folded), ...shown.filter((t) => t.group === "draw")];
  const navOpen = panes.use((s) => showing(s, "nav"));
  const sideOpen = panes.use((s) => showing(s, "side"));
  const barItems = [
    ...bar.map((t) => ({ order: t.order, node: <Button key={t.id} small onClick={() => begin(t)} title={t.key ? `${t.label} (${t.key.toUpperCase()})` : t.label}>{t.label}</Button> })),
    ...(drawGroup.length ? [{ order: DRAW_ORDER, node: <DrawGroup key="draw" items={drawGroup} onPick={begin} /> }] : []),
  ].sort((a, b) => a.order - b.order);

  const layersMenu = map && host.current && (
    <LayersMenu host={host.current} herdId={herdId} top={!phone}
      note={<>
        <View3D map={map} flat={mode.k !== "idle"} openSheet={host.current.openSheet} />
        {simWord && <p className="mapsim mono" title="Collars run by the simulator, not on animals">{simWord}</p>}
        <LandKeyCard />
      </>} />
  );

  return (
    <div className="mapview">
      <div className="mapwrap">
        <div ref={el} className="map" />
        <div className="tools">
          {mode.k === "idle" && (phone ? barItems.map((b) => b.node) : (
            <>
              {/* Every tool in one place, each with what it is for. */}
              {shown.length > 0 && <Menu trigger={<span className="btn quiet">Draw</span>} items={byUse(shown).map((t) => ({
                label: <span className="dtool">{t.label}{t.key && <kbd className="mono dim">{t.key.toUpperCase()}</kbd>}{t.hint && <small>{t.hint}</small>}</span>,
                onSelect: () => begin(t),
              }))} />}
              <Button aria-expanded={navOpen} title={navOpen ? "Hide the paddocks ([)" : "Show the paddocks ([)"} onClick={() => togglePane("nav")}>Paddocks</Button>
            </>
          ))}
          {active && activeCtx && draw.current && map && (
            <Suspense fallback={<>
              {active.mode ? <DrawHint label={active.label} kind={active.mode} /> : <span className="toolhint">{active.label}</span>}
              <Button small kind="plain" onClick={cancel}>Cancel</Button>
            </>}>
              <active.Tool map={map} draw={draw.current} herdId={herdId} ctx={activeCtx} done={cancel} />
            </Suspense>
          )}
          {(mode.k === "change" || mode.k === "reshape") && (
            <form className="toolform" onSubmit={(e) => { e.preventDefault(); void commit(); }}>
              <Button small kind="plain" onClick={cancel}>Cancel</Button>
              <Button small kind="primary" type="submit" disabled={busy}>{mode.k === "reshape" ? "Save" : "Send"}</Button>
              {err && <span className="mono err ferr">{err}</span>}
            </form>
          )}
        </div>
        {map && host.current && (phone ? layersMenu : <div className="mapright"><WeatherChip herdId={herdId} />{layersMenu}</div>)}
        {/* The herd panel's part of it, while that is put away. */}
        {!phone && !sideOpen && <HomeCard onChange={change} onFocusCollar={focusCollar} onFocusCollars={focusCollars} />}
        <Sheet open={!!sheetPad || sheet?.k === "node"} onClose={() => setSheet(undefined)} label={sheetPad ? "Paddock" : "Details"}>
          {sheetPad && <PaddockSheet key={`${sheetPad.id}:${sheet?.k === "paddock" && !!sheet.act}`} p={sheetPad} herdId={herdId} act={sheet?.k === "paddock" && sheet.act} onReshape={() => reshape(sheetPad)} onClose={() => setSheet(undefined)} />}
          {sheet?.k === "node" && sheet.node}
        </Sheet>
      </div>
      {phone && <HerdPanel onChange={change} changing={mode.k === "change"} onFocusCollar={focusCollar} onFocusCollars={focusCollars} onHoverCollar={hover} />}
    </div>
  );
}

// Room round what the map fits, clear of the desktop's card over its bottom left (shell/Home.tsx):
// beside it in a wide window, above it in a narrow one, where it lies along the foot (home.css, at the
// same width the panes go by, however wide the map itself is). Not drawn yet: the most it takes. A
// phone's map keeps most of itself.
function roomFor(el: HTMLElement) {
  const w = el.clientWidth, h = el.clientHeight;
  const even = Math.min(96, w * 0.12);
  if (isPhone() || showing(panes.get(), "side")) return { top: even, bottom: even, left: even, right: even };
  if (!panes.get().narrow) return { top: 72, bottom: 48, left: 404, right: w >= 960 ? 72 : 24 };
  const card = el.parentElement?.querySelector<HTMLElement>(".hcard")?.offsetHeight ?? h * 0.46;
  return { top: 64, bottom: card + 48, left: 48, right: 48 };
}

// The tools in the order they are reached for: the ones for the herd, then what is on the ground.
const byUse = (l: ToolItem[]) => [...l.filter((t) => t.group === "bar"), ...l.filter((t) => t.group === "draw")];

// One draw tool is a plain button; two or more are the Draw menu.
function DrawGroup({ items, onPick }: { items: ToolItem[]; onPick: (t: ToolItem) => void }) {
  if (items.length === 1) {
    const t = items[0];
    return <Button small onClick={() => onPick(t)} title={t.key ? `${t.label} (${t.key.toUpperCase()})` : t.label}>{t.label}</Button>;
  }
  return (
    <Menu trigger={<span className="btn quiet sm">Draw</span>}
      items={items.map((t) => ({ label: <>{t.label}{t.key && <kbd className="mono dim">{t.key.toUpperCase()}</kbd>}</>, onSelect: () => onPick(t) }))} />
  );
}

// The paddock's status, by where the herds' collars are: the server's own turns the moment a move
// is sent, while the animals are still in the paddock they are leaving.
function usePaddockWords(): (p: Paddock) => string {
  const herds = useStore((s) => s.state?.herds);
  const paddocks = useStore((s) => s.state?.paddocks);
  const boundary = useStore((s) => s.boundary);
  const collars = useStore((s) => s.collars);
  const decisions = useStore((s) => s.decisions);
  const now = useNow(15_000);
  const at = (herds ?? []).map((h) => ({
    ...whereabouts(h, paddocks ?? [], boundary[h.id], collars.filter((c) => c.herd_id === h.id && !c.parked_at), decisions),
    later: !!movesAt(boundary[h.id], now),
  }));
  return (p) => paddockWord(p, at);
}

function PaddockSheet({ p, herdId, act, onReshape, onClose }: { p: Paddock; herdId?: string; act?: boolean; onReshape: () => void; onClose: () => void }) {
  // Managers edit paddocks; everyone else reads them.
  const manage = useCan("manager");
  const props = { paddock: p, herdId };
  const added = sectionNodes(useSections(paddockSheet, props), props);
  const u = useUnits();
  const status = usePaddockWords()(p);
  const [name, setName] = useState(p.name);
  const [notes, setNotes] = useState(p.notes ?? "");
  // A refused edit says why under the actions.
  const [err, setErr] = useState<string>();
  const [deleting, setDeleting] = useState(false);
  const run = (f: () => Promise<unknown>) => attempt(f, { failed: setErr });
  const save = async () => {
    if (name.trim() && name !== p.name) await run(async () => {
      await api.updatePaddock(p.id, { name: name.trim() });
      await store.refresh();
    });
  };
  // Standing notes go into every decision's context.
  const saveNotes = async () => {
    const v = notes.trim();
    if (v === (p.notes ?? "")) return;
    await run(async () => {
      await api.updatePaddock(p.id, { notes: (v || null) as string | undefined });
      await store.refresh();
    });
  };
  const remove = useAction(async () => {
    await api.deletePaddock(p.id);
    onClose();
    await store.refresh();
  });
  return interleave([
    { key: "name", order: PADDOCK_SHEET.name, node: (
      <form onSubmit={(e) => { e.preventDefault(); void save(); }}>
        <Input className="title" value={name} onChange={(e) => setName(e.target.value)} onBlur={save} aria-label="Name" readOnly={!manage} tabIndex={manage ? undefined : -1} />
      </form>
    ) },
    { key: "facts", order: PADDOCK_SHEET.facts, node: <p className="facts mono">{u.area(p.area_ha)}  {status}</p> },
    { key: "move", order: PADDOCK_SHEET.facts + 5, node: manage && <MoveHere paddock={p} herdId={herdId} onSent={onClose} start={act} /> },
    { key: "notes", order: PADDOCK_SHEET.notes, node: (manage || notes) && <AutoText value={notes} onChange={setNotes} onBlur={saveNotes} placeholder="Notes" aria-label="Notes" readOnly={!manage} /> },
    { key: "actions", order: PADDOCK_SHEET.actions, node: manage && (deleting ? (
      <div className="pddel" role="group" aria-label={`Delete ${p.name}?`}>
        <p role="status"><b>Delete {p.name}?</b> Its shape, notes and exclusions go for good.</p>
        <div className="acts">
          <Button small className="danger" disabled={remove.busy} onClick={() => void remove.run()}>Delete</Button>
          <Button small kind="plain" autoFocus disabled={remove.busy} onClick={() => { remove.clear(); setDeleting(false); }}>Keep</Button>
        </div>
        <ActionError action={remove} />
      </div>
    ) : (
      <div className="acts pdquiet">
        <Button small kind="plain" onClick={onReshape}>Reshape</Button>
        <PaddockCopy paddock={p} />
        <Button small kind="plain" onClick={() => setDeleting(true)}>Delete</Button>
        {err && <span className="mono err">{err}</span>}
      </div>
    )) },
  ], added);
}

// A textarea that grows with its text.
function AutoText({ value, onChange, ...rest }: { value: string; onChange: (v: string) => void } & Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, "value" | "onChange">) {
  const ref = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight + 2}px`;
  }, [value]);
  return <textarea ref={ref} className="input notes" rows={1} spellCheck={false} value={value} onChange={(e) => onChange(e.target.value)} {...rest} />;
}
