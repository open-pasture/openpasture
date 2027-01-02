// One box for anything about this ground: a question the farm's own engine answers, looking up what
// it needs as it goes, or a search of what others have written and of the sources there are to ask.

import { useEffect, useRef, useState } from "react";
import { alexandria, library, type Asked, type Found, type Research, type Tool, type Where } from "../../api/library";
import { ActionError } from "../../shell/ActionError";
import { errorText, useAction } from "../../store/action";
import { Button, Input } from "../../ui";
import { Out, Prose } from "./Bits";
import { plural, stepText } from "./words";

const POLL_MS = 1500;
const EXAMPLES = ["How dry is it here compared with other years?", "Which ground here stays wettest, and when should stock stay off it?", "What do the universities say about winter grazing on this kind of grass?"];

export function AskBox({ where, about, spent }: { where: Where; about: string; spent(): void }) {
  const [q, setQ] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const [asked, setAsked] = useState<{ question: string; of: string } & Partial<Asked>>();
  const [found, setFound] = useState<{ q: string; research?: Research; tools?: Tool[]; error?: string }>();

  const ask = useAction(async (question: string) => {
    setFound(undefined);
    setAsked({ question, of: about });
    try {
      const { id } = await library.ask(question, where);
      setAsked({ question, of: about, id });
    } catch (e) {
      setAsked(undefined);
      throw e;
    }
  });
  const id = asked?.id, done = asked?.done;
  useEffect(() => {
    if (!id || done) return;
    let live = true;
    const t = setInterval(() => {
      library.answer(id).then(
        (a) => {
          if (!live) return;
          setAsked((s) => (s?.id === id ? { ...s, ...a } : s));
          if (a.done) spent();
        },
        // Out of touch: the next look has it. Gone (the server started again) says so.
        (e) => live && (e as { status?: number }).status === 404 && setAsked((s) => (s?.id === id ? { ...s, done: true, error: errorText(e) } : s)),
      );
    }, POLL_MS);
    return () => {
      live = false;
      clearInterval(t);
    };
  }, [id, done]); // eslint-disable-line react-hooks/exhaustive-deps

  const search = useAction(async (words: string) => {
    setAsked(undefined);
    setFound(undefined);
    // Either can fail and leave the other's answer standing.
    const [research, tools] = await Promise.allSettled([library.research(words), alexandria.find(words)]);
    if (research.status === "rejected" && tools.status === "rejected") throw research.reason;
    setFound({
      q: words,
      research: research.status === "fulfilled" ? research.value : undefined,
      tools: tools.status === "fulfilled" ? tools.value.tools : undefined,
      error: research.status === "rejected" ? errorText(research.reason) : undefined,
    });
    spent();
  });

  const words = q.trim();
  const busy = ask.busy || search.busy || (!!asked && !asked.done);
  return (
    <div className="lask">
      <form onSubmit={(e) => { e.preventDefault(); if (words && !busy) void ask.run(words); }}>
        <Input ref={input} value={q} onChange={(e) => setQ(e.target.value)} placeholder="Ask or search anything about this ground" aria-label="Ask or search" maxLength={1000} />
        <Button type="submit" kind="primary" disabled={!words || busy}>Ask</Button>
        <Button disabled={words.length < 3 || busy} onClick={() => void search.run(words)}>Search</Button>
      </form>
      {!asked && !found && !busy && (
        <ul className="lexamples">
          {EXAMPLES.map((x) => <li key={x}><button type="button" onClick={() => { setQ(x); input.current?.focus(); }}>{x}</button></li>)}
        </ul>
      )}
      <ActionError action={ask} />
      <ActionError action={search} />
      {search.busy && <p className="lnone" role="status">Searching guides, papers and sources.</p>}
      {asked && <Answer a={asked} />}
      {found && <Results f={found} use={(t) => { setQ(`With ${t.name || t.capability} (${t.provider}): `); input.current?.focus(); }} />}
    </div>
  );
}

function Answer({ a }: { a: { question: string; of: string } & Partial<Asked> }) {
  const steps = a.steps ?? [];
  return (
    <div className="lanswer" aria-live="polite">
      <p className="lq">{a.question} <span>{a.of}</span></p>
      {!a.done && <p className="lnone">{steps.length ? stepText(steps.at(-1)!) : "Thinking"}</p>}
      {a.answer && <p className="lprose"><Prose text={a.answer} /></p>}
      {a.error && <p className="err">{a.error}</p>}
      {a.done && steps.length > 0 && (
        <details className="lmore">
          <summary>What it looked up, {plural(steps.length, "step")}</summary>
          <ol>{steps.map((s, i) => <li key={i}>{stepText(s)}</li>)}</ol>
        </details>
      )}
    </div>
  );
}

function Results({ f, use }: { f: { q: string; research?: Research; tools?: Tool[]; error?: string }; use(t: Tool): void }) {
  const { research: r, tools = [] } = f;
  const none = !r?.guides.length && !r?.papers.length && !tools.length;
  return (
    <div className="lfound">
      {none && !f.error && <p className="lnone">Nothing found for “{f.q}”. Fewer, plainer words find more.</p>}
      {f.error && <p className="err">{f.error}</p>}
      {!!r?.guides.length && <Group title="University guides" of={r.guides} />}
      {!!r?.papers.length && <Group title="Research papers" of={r.papers} />}
      {tools.length > 0 && (
        <section>
          <h3>Sources to ask</h3>
          <ul>
            {tools.map((t) => (
              <li key={`${t.provider}/${t.capability}`}>
                <b className="lcut">{t.name || t.capability}</b>
                {t.description && <p>{t.description}</p>}
                <small>{t.provider}{t.credits != null && `, ${plural(t.credits, "credit")}${t.per_record ? " a record" : ""}`} <button type="button" className="llink" onClick={() => use(t)}>Ask with it</button></small>
              </li>
            ))}
          </ul>
        </section>
      )}
      {!!r?.failed.length && <p className="lfrom">Didn't answer: {r.failed.join(", ")}.</p>}
      {!!r?.credits && <p className="lfrom">This search took {plural(r.credits, "credit")}.</p>}
    </div>
  );
}

function Group({ title, of }: { title: string; of: Found[] }) {
  return (
    <section>
      <h3>{title}</h3>
      <ul>
        {of.map((x, i) => (
          <li key={i}>
            <b><Out url={x.url}>{x.title}</Out></b>
            {x.summary && <p>{x.summary}</p>}
            <small>{[x.from, x.year].filter(Boolean).join(", ")}</small>
          </li>
        ))}
      </ul>
    </section>
  );
}
