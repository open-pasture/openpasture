import { useEffect, useRef, useState, type FormEvent } from "react";
import * as maplibregl from "maplibre-gl";
import type { Map as MLMap } from "maplibre-gl";
import { api, ApiError, type LonLat, type Polygon, type Species } from "../api";
import { store, useStore } from "../store";
import { C, createMap, fc, fitPolys, onLoad, setData } from "../map/base";
import { Labels, paddockLabels } from "../map/layers";
import { createDraw, current, editPolygon, type Draw } from "../map/draw";
import { isTouch } from "../features/m/phone";
import { areaHa } from "../geo";
import { Button, Input, Mark, Segmented } from "../ui";
import { Story } from "../sim/Story";
import { useUnits } from "../units";
import { useKey } from "../util";
import { drawHint } from "../map/hint";
import { closerZoom, escapeDoes, farFrom, findPlace, firstStep, headCount, keysHint, savedByTry, PIN_ZOOM, placeHint, stepBefore, STEP_NAME, STEPS } from "./setup";

// Flint Hills, Kansas: open rangeland under the first question.
const RANGE: LonLat = [-96.476, 38.59];
// Pulled back from the range so they can find their own place.
const COUNTRY = { center: [-96, 38] as LonLat, zoom: 3.2 };

// One question per screen: name, place, first paddock, herd. The farm is saved at "Put the farm
// here" and the paddock at "Save paddock", so a reload picks up from what the server has; going
// back over either changes that same record.
export function FirstRun() {
  const state = useStore((s) => s.state)!;
  const farm = state.farm;
  const u = useUnits();
  const [step, setStep] = useState(() => firstStep(state));
  const [name, setName] = useState(farm?.name ?? "");
  const [place, setPlace] = useState("");
  const [found, setFound] = useState(false);
  const [center, setCenter] = useState<LonLat | undefined>(farm?.center);
  const [view, setView] = useState({ zoom: 0, seen: false });
  const [shape, setShape] = useState<Polygon>(); // the finished outline
  const [draft, setDraft] = useState<{ ring: Polygon; corners: number }>(); // the one being drawn
  const [pname, setPname] = useState(state.paddocks[0]?.name ?? "P1");
  const [herd, setHerd] = useState({ name: "Herd 1", count: "", species: "cattle" as Species });
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string>();
  const [ready, setReady] = useState(false);
  const [keys, setKeys] = useState(false); // the map is being worked by keyboard
  const [touch] = useState(isTouch);

  const el = useRef<HTMLDivElement>(null);
  const card = useRef<HTMLFormElement>(null);
  const head = useRef<HTMLInputElement>(null);
  const map = useRef<MLMap>(null);
  const draw = useRef<Draw>(null);
  const pin = useRef<maplibregl.Marker>(null);
  const labels = useRef<Labels>(null);
  // The records this setup made, or picked up from the server when it opened, and what it has sent.
  const mine = useRef<{ paddock?: string; herd?: string }>({ paddock: state.paddocks[0]?.id });
  const tries = useRef({ paddocks: [] as { name: string; geometry: Polygon }[], herds: [] as { name: string; species: Species; count: number }[] });
  const camera = useRef(COUNTRY); // where the place step was left
  const searching = useRef<AbortController>(null);
  const stepRef = useRef(step);
  stepRef.current = step;
  const centerRef = useRef(center);
  centerRef.current = center;

  // Whether the pin can be seen: on the map and not under the card.
  const look = () => {
    const m = map.current!;
    const at = centerRef.current && m.project(centerRef.current);
    const { clientWidth: w, clientHeight: h } = m.getContainer();
    const seen = !!at && at.x >= 0 && at.y >= 0 && at.x <= w && at.y <= h - (card.current?.offsetHeight ?? 0);
    setView({ zoom: m.getZoom(), seen });
  };

  // A click, or Enter at the cross: the farm goes there, once the map is close enough to mean it.
  const pick = (at: maplibregl.LngLat) => {
    const m = map.current!;
    if (m.getZoom() < PIN_ZOOM) return void m.easeTo({ center: at, zoom: closerZoom(m.getZoom()), duration: 700 });
    setCenter(at.toArray() as LonLat);
  };

  useEffect(() => {
    const m = createMap(el.current!, farm ? { center: farm.center, zoom: 16 } : { zoom: 15.8, center: RANGE });
    map.current = m;
    onLoad(m, () => {
      // The outline, under terra-draw's thin line and handles: a dark edge keeps it readable on
      // pale ground and roofs as well as on trees.
      setData(m, "setup", fc([]));
      m.addLayer({ id: "setup-fill", type: "fill", source: "setup", paint: { "fill-color": C.fg, "fill-opacity": 0.1 } });
      m.addLayer({ id: "setup-edge", type: "line", source: "setup", layout: { "line-join": "round" }, paint: { "line-color": C.ink, "line-width": 7, "line-opacity": 0.7 } });
      m.addLayer({ id: "setup-line", type: "line", source: "setup", layout: { "line-join": "round" }, paint: { "line-color": ["get", "color"], "line-width": 3 } });
      labels.current = new Labels(m);
      const d = (draw.current = createDraw(m));
      d.on("change", () => {
        if (stepRef.current !== "paddock") return;
        const g = current(d);
        if (d.getMode() === "edit") return void (g && setShape(g));
        const corners = d.getSnapshot().find((f) => f.geometry.type === "Polygon")?.properties.committedCoordinateCount;
        setDraft(g && { ring: g, corners: Number(corners ?? 0) });
      });
      d.on("finish", (id, ctx) => {
        if (ctx.action !== "draw") return;
        d.setMode("edit");
        d.selectFeature(id);
        setDraft(undefined);
        const g = current(d)!;
        setShape(g);
        // The card grows with the outline done: if it now covers a corner, the map makes room.
        requestAnimationFrame(() => {
          const foot = el.current!.clientHeight - card.current!.offsetHeight - 28;
          if (g.coordinates[0].some((c) => m.project(c).y > foot)) fitPolys(m, [g], room(), true);
        });
      });
      setReady(true);
    });
    m.on("moveend", look);
    m.on("click", (e) => {
      if (stepRef.current === "place" && !pin.current?.getElement().contains(e.originalEvent.target as Node)) pick(e.lngLat);
    });

    // The map by keyboard: it has its own keys to move and zoom, and a cross to aim with.
    const canvas = m.getCanvas();
    canvas.setAttribute("aria-label", "Map. Arrow keys move it, plus and minus zoom.");
    // terra-draw draws from pointer events, so a corner at the cross is a click there.
    const atCross = (type: string) => {
      const r = canvas.getBoundingClientRect();
      canvas.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, button: type === "pointermove" ? -1 : 0, clientX: r.left + r.width / 2, clientY: r.top + r.height / 2 }));
    };
    let byKey = false;
    const setByKey = (v: boolean) => setKeys((byKey = v));
    canvas.addEventListener("focus", () => setByKey(canvas.matches(":focus-visible")));
    canvas.addEventListener("blur", () => setByKey(false));
    canvas.addEventListener("pointerdown", (e) => e.isTrusted && setByKey(false));
    canvas.addEventListener("keydown", (e) => {
      if (e.key === "Tab" || e.key === "Escape" || e.metaKey || e.ctrlKey || e.altKey) return;
      setByKey(true);
      if (stepRef.current === "place" && (e.key === "Enter" || e.key === " ")) pick(m.getCenter());
      else if (stepRef.current === "paddock" && e.key === " " && !e.repeat) {
        atCross("pointerdown");
        atCross("pointerup");
      }
    });
    m.on("move", () => byKey && draw.current?.getMode() === "paddock" && atCross("pointermove"));
    return () => {
      searching.current?.abort();
      m.remove();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Around the card at the foot of the screen.
  const room = () => {
    const h = el.current!.clientHeight;
    return { top: Math.min(72, h * 0.15), left: 32, right: 32, bottom: Math.min((card.current?.offsetHeight ?? 0) + 56, h * 0.6) };
  };

  // Each step's map: where it looks, and whether it draws. Going back finds things as they were left.
  useEffect(() => {
    const m = map.current!, d = draw.current;
    if (!ready || !d) return;
    let frame = 0;
    d.clear();
    d.setMode("static");
    setDraft(undefined);
    if (step === "name" && !farm) m.jumpTo({ center: RANGE, zoom: 15.8 });
    if (step === "place") m.flyTo(center ? { center, zoom: Math.max(m.getZoom(), 15), duration: 900 } : { ...camera.current, duration: 1800 });
    if (step === "paddock") {
      const saved = state.paddocks[0]?.geometry;
      const at = farm?.center ?? center;
      const g = [shape, saved].find((g) => g && !(at && farFrom(at, g)));
      setShape(g);
      if (g) {
        editPolygon(d, g, "paddock");
        frame = requestAnimationFrame(() => fitPolys(m, [g], room(), true)); // once the card has its name field
      } else {
        d.setMode("paddock");
        if (at) m.easeTo({ center: at, zoom: Math.max(m.getZoom(), 16), duration: 700 });
      }
    }
    if (step === "herd") fitPolys(m, state.paddocks.map((p) => p.geometry), room(), true);
    return () => cancelAnimationFrame(frame);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [step, ready]);

  // The outline in hand, or the saved paddocks once there is nothing left to draw.
  useEffect(() => {
    if (!ready) return;
    const drawing = step === "paddock";
    const mine = draft?.ring ?? shape;
    const gs = drawing ? (mine ? [mine] : []) : step === "herd" ? state.paddocks.map((p) => p.geometry) : [];
    const color = drawing && !draft ? C.grass : C.fg;
    setData(map.current!, "setup", fc(gs.map((geometry) => ({ type: "Feature", properties: { color }, geometry }))));
    labels.current!.set(step === "herd" ? paddockLabels(state.paddocks) : []);
  }, [ready, step, shape, draft, state.paddocks]);

  // The pin: what "Put the farm here" will use, drawn as soon as there is one.
  useEffect(() => {
    const m = map.current!;
    if (step !== "place" || !center) return void pin.current?.remove();
    if (!pin.current) {
      const d = document.createElement("div");
      d.className = "farmpin";
      d.tabIndex = 0;
      d.setAttribute("role", "button");
      d.setAttribute("aria-label", "The farm's pin. Arrow keys move it.");
      const p = (pin.current = new maplibregl.Marker({ element: d, anchor: "bottom", draggable: true }));
      p.on("dragend", () => setCenter(p.getLngLat().toArray() as LonLat));
      d.addEventListener("keydown", (e) => {
        const by = { ArrowUp: [0, -8], ArrowDown: [0, 8], ArrowLeft: [-8, 0], ArrowRight: [8, 0] }[e.key];
        if (!by) return;
        e.preventDefault();
        e.stopPropagation();
        const at = m.project(p.getLngLat());
        p.setLngLat(m.unproject([at.x + by[0], at.y + by[1]])); // now, so a held key moves on from there
        setCenter(p.getLngLat().toArray() as LonLat);
      });
    }
    pin.current.setLngLat(center);
    if (!pin.current.getElement().isConnected) pin.current.addTo(m); // adding it again would drop its focus
    look();
  }, [step, center]);

  const hasShape = !!shape;
  // A step's button goes away with its step: leave the focus on the next one's card (or on the
  // map, for someone working it by keyboard), not on nothing.
  useEffect(() => {
    if (document.activeElement === document.body) card.current?.focus({ preventScroll: true });
  }, [step, hasShape]);

  const go = (s: typeof step) => {
    if (step === "place") {
      searching.current?.abort();
      const m = map.current!;
      camera.current = { center: m.getCenter().toArray() as LonLat, zoom: m.getZoom() };
    }
    setErr(undefined);
    setStep(s);
  };

  // One thing at a time. Buttons stay focusable meanwhile (aria-disabled), so a failure leaves the
  // focus where it was.
  const run = async (f: () => Promise<void>) => {
    if (busy) return;
    setBusy(true);
    setErr(undefined);
    try {
      await f();
    } catch (e) {
      setErr((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const back = stepBefore(step);
  const goBack = () => {
    if (back && (!busy || searching.current)) go(back);
  };
  const startOver = () => {
    if (busy) return;
    draw.current!.clear();
    draw.current!.setMode("paddock");
    setShape(undefined);
    setDraft(undefined);
    setErr(undefined);
  };
  useKey((e) => {
    if (e.key !== "Escape" || e.isComposing) return;
    const does = escapeDoes(step, draft?.corners ?? 0);
    if (does === "restart") startOver();
    else if (does) goBack();
  }, [step, busy, draft]);

  const search = async () => {
    const q = place.trim();
    if (!q || busy) return;
    const ac = (searching.current = new AbortController());
    setErr(undefined);
    setBusy(true);
    try {
      const [w, s, e, n] = await findPlace(q, navigator.language, ac.signal);
      setFound(true);
      if (touch) (document.activeElement as HTMLElement | null)?.blur(); // the keyboard off the map
      map.current!.fitBounds([[w, s], [e, n]], { maxZoom: 16, duration: 1200, padding: room() });
    } catch (e) {
      if (!ac.signal.aborted) setErr((e as Error).message);
    } finally {
      searching.current = null;
      setBusy(false);
    }
  };

  const saveName = () => {
    const n = name.trim();
    if (!n) return;
    if (!farm || n === farm.name) return go("place");
    void run(async () => {
      await api.updateFarm({ name: n });
      await store.refresh();
      go("place");
    });
  };

  const saveFarm = () => run(async () => {
    if (!center) return;
    const f = { name: name.trim(), center };
    if (farm) await api.updateFarm(f);
    else
      try {
        await api.createFarm({ ...f, timezone: Intl.DateTimeFormat().resolvedOptions().timeZone });
      } catch (e) {
        // Made already, by a try whose answer got lost or on another screen: it is this one.
        if (!(e instanceof ApiError) || e.status !== 409) throw e;
        await api.updateFarm(f);
      }
    await store.refresh(); // the farm's units come with it
    go("paddock");
  });

  const savePaddock = () => run(async () => {
    if (!shape) return;
    const p = { name: pname.trim() || "P1", geometry: shape };
    // A try whose answer got lost may have saved it.
    if (!mine.current.paddock && tries.current.paddocks.length) mine.current.paddock = savedByTry(await api.paddocks(), tries.current.paddocks)?.id;
    if (mine.current.paddock) await api.updatePaddock(mine.current.paddock, p);
    else {
      tries.current.paddocks.push(p);
      mine.current.paddock = (await api.createPaddock(p)).id;
    }
    await store.refresh();
    go("herd");
  });

  const saveHerd = () => {
    const count = headCount(herd.count);
    if (!count) {
      setErr("Type how many head are in the herd.");
      return head.current?.focus();
    }
    void run(async () => {
      const h = { name: herd.name.trim() || "Herd 1", species: herd.species, count };
      const paddock_id = mine.current.paddock ?? state.paddocks[0]?.id;
      if (!mine.current.herd && tries.current.herds.length) mine.current.herd = savedByTry(await api.herds(), tries.current.herds)?.id;
      if (mine.current.herd) await api.updateHerd(mine.current.herd, { ...h, paddock_id });
      else {
        tries.current.herds.push(h);
        mine.current.herd = (await api.createHerd({ ...h, paddock_id })).id;
      }
      // Out of setup, onto the map, which opens on the paddocks.
      location.hash = "/map";
      await store.refresh();
      if (!store.get().state?.herds.length) throw new Error("The herd is saved, but the server stopped answering. Try again.");
    });
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (step === "name") saveName();
    else if (step === "place") void search();
    else if (step === "paddock") void savePaddock();
    else saveHerd();
  };

  const pinned = center ? (view.seen ? "seen" : "off") : "none";
  const ask = {
    name: "What is your farm called?",
    place: keys ? keysHint("place") : placeHint({ zoom: view.zoom, found, pin: pinned, touch }),
    paddock: shape ? "Drag a corner to adjust it, then save." : keys ? keysHint("paddock") : drawHint("paddock", draft?.corners ?? 0, touch) + ".",
    herd: `Add the herd that starts in ${state.paddocks[0]?.name ?? pname}.`,
  }[step];

  return (
    <div className="first" data-step={step}>
      <div ref={el} className="map" />
      <div className="veil" />
      {!farm && <Story active={step === "name"} />}
      {keys && (step === "place" || (step === "paddock" && !shape)) && <span className="cross" aria-hidden="true" />}
      <div className="corner">
        <Mark size={18} />
        <span className="dots" aria-hidden="true">
          {STEPS.map((s) => <i key={s} className={s === step ? "on" : STEPS.indexOf(s) < STEPS.indexOf(step) ? "done" : undefined} />)}
        </span>
      </div>

      <form ref={card} className="setup" tabIndex={-1} aria-label="Set up the farm" onSubmit={submit}>
        <p className="which"><b>{STEP_NAME[step]}</b> <span>Step {STEPS.indexOf(step) + 1} of {STEPS.length}</span></p>
        <p className="say" aria-live="polite">{ask}</p>

        {step === "name" && (
          <Input key="name" big autoFocus placeholder="Farm name" aria-label="Farm name" value={name} onChange={(e) => { setName(e.target.value); setErr(undefined); }} />
        )}

        {step === "place" && (
          <div className="find" aria-busy={busy}>
            <Input key="place" enterKeyHint="search" autoFocus={!touch} placeholder="Town or address" aria-label="Town or address"
              aria-invalid={!!err} aria-describedby={err ? "setup-why" : undefined}
              value={place} onChange={(e) => { setPlace(e.target.value); setErr(undefined); }} />
            <Button type="submit" aria-disabled={busy} disabled={!place.trim()}>{searching.current ? "Searching…" : "Search"}</Button>
          </div>
        )}

        {step === "paddock" && shape && (
          <div className="named">
            <label className="fld">Paddock name
              <Input key="paddock" autoFocus={!touch} value={pname} onChange={(e) => { setPname(e.target.value); setErr(undefined); }} />
            </label>
            <span className="area mono">{u.area(areaHa(shape))}</span>
          </div>
        )}

        {step === "herd" && (
          <div className="flds">
            <label className="fld">Herd name
              <Input value={herd.name} onChange={(e) => { setHerd({ ...herd, name: e.target.value }); setErr(undefined); }} />
            </label>
            <label className="fld count">Head
              <Input ref={head} mono autoFocus={!touch} inputMode="numeric" maxLength={5} placeholder="How many" aria-invalid={!!err && !headCount(herd.count)}
                value={herd.count} onChange={(e) => { setHerd({ ...herd, count: e.target.value.replace(/\D/g, "") }); setErr(undefined); }} />
            </label>
            <div className="fld kind"><span aria-hidden="true">Species</span>
              <Segmented label="Species" value={herd.species} onChange={(species) => setHerd({ ...herd, species })}
                options={[{ value: "cattle", label: "Cattle" }, { value: "sheep", label: "Sheep" }, { value: "goats", label: "Goats" }]} />
            </div>
          </div>
        )}

        {err && <p className="why" id="setup-why" role="alert">{err}</p>}

        <div className="acts">
          {back && <Button aria-disabled={busy && !searching.current} onClick={goBack}>Back</Button>}
          {step === "paddock" && (shape || draft) && <Button aria-disabled={busy} onClick={startOver}>{shape ? "Redraw" : "Start over"}</Button>}
          {step === "paddock" && draft && draft.corners >= 3 && <span className="area mono">{u.area(areaHa(draft.ring))}</span>}
          <span className="gap" />
          {step === "name" && <Button type="submit" kind="primary" aria-disabled={busy} disabled={!name.trim()}>{farm ? "Next" : "Start"}</Button>}
          {step === "place" && pinned === "seen" && <Button kind="primary" aria-disabled={busy} onClick={saveFarm}>Put the farm here</Button>}
          {step === "paddock" && shape && <Button type="submit" kind="primary" aria-disabled={busy}>{busy ? "Saving…" : "Save paddock"}</Button>}
          {step === "herd" && <Button type="submit" kind="primary" aria-disabled={busy}>{busy ? "Saving…" : "Finish"}</Button>}
        </div>
      </form>
    </div>
  );
}
