import { createRoot } from "react-dom/client";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/app.css";
import { App } from "./App";
import { Updated } from "./shell/Updated";

createRoot(document.getElementById("root")!).render(<><App /><Updated /></>);
