// Every feature registers itself here, one import line per stream, under its own anchor
// (field-ready §1.1 order). Imported by App before the first render.

// @HUB
// @HUB-UI
import "./hub-ui";
// @E-lib
// @E-srv
import "./e-srv";
// @J
import "./j";
// @A-engine
import "./a-engine";
// @A-notify
import "./a-notify";
// @D
import "./d";
// @K-animals
import "./k-animals";
// @K-files
import "./k-files";
// @I
import "./i";
// @B
import "./b";
// Land data: the 3D map, its layers, the paddock's lie of the land.
import "./land";
// The Land view: everything on record about the ground, on any day.
import "./library";
// @G
import "./g";
// @P
import "./p";
// @Q
// @C
import "./c";
// @F
import "./f";
// @S
import "./s";
// @A3
import "./a3";
// @H
import "./h";
// @L
// @M
import "./m";
// Fleet: units, factory tests, firmware, the herd network, the collar console.
import "./fleet";
// Farm rules for the agent, the safety gate's hold in the send tools.
import "./rules";
// @Z
