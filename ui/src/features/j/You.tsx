// Settings > You: your own name, phone and email when you aren't the owner, and Sign out for a
// browser signed in with its own token.

import { setToken } from "../../api";
import { people } from "../../api/j";
import { forgetLastSeen } from "../m/offline-run";
import { current } from "../m/subscribe";
import { loadMe, useMe } from "../../store/me";
import { Button } from "../../ui";
import { Field } from "./Field";
import { fieldChange, formatPhone, ROLE_ABOUT, ROLE_LABEL, showYou } from "./signin";

export function You() {
  const me = useMe();
  if (!me?.user || !showYou(me)) return null;
  const user = me.user;
  const save = (key: "name" | "phone" | "email") => async (v: string) => {
    const change = fieldChange(key, v, user[key]);
    if (!change) return;
    await people.profile(change);
    await loadMe();
  };
  const signout = async () => {
    // Signing out also takes this browser's alerts off it (the server drops its subscription with
    // the token) and the farm's offline copy out of it.
    await current()
      .then((sub) => sub?.unsubscribe())
      .catch(() => {});
    await people.signout().catch(() => {});
    forgetLastSeen();
    setToken("");
    location.replace("#/");
    location.reload();
  };
  return (
    <div className="you">
      {me.role !== "owner" && (
        <>
          <div className="line">
            <Field value={user.name} label="Name" onSave={save("name")} className="pname" />
            <span className="yrole">{ROLE_LABEL[me.role]}</span>
          </div>
          <p className="shint">{ROLE_ABOUT[me.role]}</p>
          <div className="line">
            <Field value={formatPhone(user.phone)} label="Phone" mono inputMode="tel" onSave={save("phone")} />
            <Field value={user.email ?? ""} label="Email" type="email" onSave={save("email")} />
          </div>
        </>
      )}
      {me.via === "user_token" && <div className="line"><Button small kind="plain" onClick={signout}>Sign out</Button></div>}
    </div>
  );
}
