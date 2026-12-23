import { afterEach, beforeEach, expect, jest, test } from "bun:test";
import { createHold } from "./hold";

let said: string[];
const make = () => createHold(600, { onDown: (d) => said.push(d ? "down" : "up"), onDone: () => said.push("done"), onShort: () => said.push("short") });

beforeEach(() => {
  said = [];
  jest.useFakeTimers();
});
afterEach(() => void jest.useRealTimers());

test("a press held long enough goes once", () => {
  const h = make();
  h.press(1);
  jest.advanceTimersByTime(599);
  expect(said).toEqual(["down"]);
  jest.advanceTimersByTime(5000);
  h.release(1);
  expect(said).toEqual(["down", "up", "done"]);
});

test("a short press sends nothing", () => {
  const h = make();
  h.press(1);
  jest.advanceTimersByTime(300);
  h.release(1);
  jest.advanceTimersByTime(5000);
  expect(said).toEqual(["down", "up", "short"]);
});

test("two short overlapping touches never add up to a hold", () => {
  const h = make();
  h.press(1);
  jest.advanceTimersByTime(300);
  expect(h.press(2)).toBe(false);
  jest.advanceTimersByTime(100);
  h.release(1);
  h.release(2);
  jest.advanceTimersByTime(5000);
  expect(said).toEqual(["down", "up", "short"]);
});

test("the second finger lifting doesn't end the first one's press", () => {
  const h = make();
  h.press(1);
  h.press(2);
  h.release(2);
  h.cancel(2);
  jest.advanceTimersByTime(600);
  expect(said).toEqual(["down", "up", "done"]);
});

test("a press taken away sends nothing, and the next one starts over", () => {
  const h = make();
  h.press(1);
  jest.advanceTimersByTime(500);
  h.cancel();
  h.press(1);
  jest.advanceTimersByTime(500);
  expect(said).toEqual(["down", "up", "down"]);
  jest.advanceTimersByTime(100);
  expect(said).toEqual(["down", "up", "down", "up", "done"]);
});
