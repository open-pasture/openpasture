import { expect, test } from "bun:test";
import { ackWords } from "./ack";

test("the ack line reads in words", () => {
  expect(ackWords({ n: 6, of: 6, held: false })).toBe("Boundary on 6 of 6 collars");
  expect(ackWords({ n: 0, of: 1, held: false })).toBe("Boundary on 0 of 1 collar");
});

test("a boundary not in effect yet says so", () => {
  expect(ackWords({ n: 2, of: 6, held: true })).toBe("Next boundary on 2 of 6 collars");
});
