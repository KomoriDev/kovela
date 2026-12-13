import test from "node:test";
import assert from "node:assert/strict";
import { createDeviceReader } from "../src/model.js";

test("slow firmware can resolve after 1.2 s without racing a retry", async t => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const readDevice = createDeviceReader();
  const calls = [];
  const pending = readDevice({getInfo(request) { calls.push(request); }}, setTimeout, clearTimeout);
  t.mock.timers.tick(1300);
  calls[0].success({model: "ap", product: "Dev Product", deviceModel: "miwear.watch.o66cn", serial: "private"});
  assert.equal((await pending).model, "Xiaomi Smart Band 10");
  assert.equal(calls.length, 1);
});

test("two missing callbacks release the page, late success cannot poison the next read", async t => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const readDevice = createDeviceReader();
  const calls = [];
  const device = {getInfo(request) { calls.push(request); }};
  const pending = readDevice(device, setTimeout, clearTimeout);
  t.mock.timers.tick(2500);
  assert.equal(calls.length, 2);
  t.mock.timers.tick(2500);
  assert.equal((await pending).model, "");
  assert.equal(calls.length, 2);
  calls[0].success({model: "Wrong"});
  const next = readDevice(device, setTimeout, clearTimeout);
  calls[2].success({model: "Watch 6", screenWidth: 432, screenHeight: 514, miDeviceAlias: "private"});
  assert.deepEqual(await next, {model: "Watch 6", screenWidth: 432, screenHeight: 514, screenShape: undefined});
});
