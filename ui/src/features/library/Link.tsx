import type { Paddock } from "../../api";
import { hashAt } from "./words";

// The paddock sheet's way to everything on record about it.
export function PaddockLibrary({ paddock }: { paddock: Paddock }) {
  return <a className="btn quiet sm llib" href={hashAt({ paddock: paddock.id })}>Weather, photos and records</a>;
}
