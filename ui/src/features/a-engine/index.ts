// Alerts: the top bar count and list (key a), the herd panel's first rows, the map overlay,
// Settings > Alerts, how alerts reach each person, Data > Alerts.

import { dataSections, herdPanel, peopleRow, settingsSections, shortcuts, topbar } from "../../registry";
import { overlays } from "../../map/overlays";
import { store } from "../../store";
import { alertList, alerts, applyAlert, loadAlerts } from "../../store/a-engine";
import "../../styles/a-engine.css";
import { AlertHistory } from "./History";
import { alertOverlay } from "./overlay";
import { HerdAlerts } from "./Panel";
import { MyAlerts, PersonAlerts } from "./Person";
import { AlertSettings } from "./Settings";
import { AlertsTopbar } from "./Topbar";

store.on("alert", (e) => applyAlert(e.alert));
store.on("resync", () => void loadAlerts());

// On the desktop the rail's asks (shell/Desk.tsx) carry alerts, with the herd's waiting call.
topbar.register({ id: "alerts", order: 10, at: "phone", Item: AlertsTopbar });
shortcuts.register({
  id: "alerts", key: "a",
  when: () => alerts.get().list.length > 0,
  run: () => alertList.set({ open: !alertList.get().open }),
});
herdPanel.register({ id: "alerts", order: 10, Section: HerdAlerts });
overlays.register(alertOverlay);
settingsSections.register({ id: "alerts", group: "Alerts and texting", label: "Alerts", order: 10, minRole: "manager", about: "What openpasture watches for. Turn each one on or off, and set how long or how low before it tells you.", Section: AlertSettings });
peopleRow.register({ id: "alerts", order: 20, minRole: "owner", Section: PersonAlerts });
settingsSections.register({ id: "alerts-mine", group: "Alerts and texting", label: "Your alerts", order: 20, minRole: "hand", about: "How alerts reach you, and when.", Section: MyAlerts });
dataSections.register({ id: "alerts", label: "Alerts", order: 35, Section: AlertHistory });
