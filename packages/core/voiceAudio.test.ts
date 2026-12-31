import { test } from "node:test";
import assert from "node:assert/strict";
import { detector, newReplies, stamp, wav } from "./voiceAudio.ts";

const sample = (level: number) => new Float32Array(320).fill(level);
test("speech starts once, keeps the lead-in and closes on a pause", () => {
  const listen = detector();
  let starts = 0;
  for (let i = 0; i < 120; i++) {
    const frame = listen(sample(i < 15 ? 0 : 0.09), false);
    if (frame.start) starts++;
    assert.equal(!!frame.final, false);
  }
  for (let i = 0; i < 37; i++) assert.ok(!listen(sample(0), false).final);
  const end = listen(sample(0), false);
  assert.equal(starts, 1);
  assert.ok(end.final && end.audio);
  assert.equal(end.audio.length, 154);
  assert.equal(end.audio[0][0], 0);
  assert.ok(!listen(sample(0), false).final);
});

test("soft playback leakage and brief taps do not open the mic", () => {
  const listen = detector();
  for (let i = 0; i < 50; i++) assert.ok(!listen(sample(i < 4 ? 0.1 : 0.018), true).start);
  assert.ok(Array.from({ length: 10 }, () => listen(sample(0.1), true)).some(f => f.start));
});

test("mono WAV has a matching size and clipped samples", () => {
  const bytes = Buffer.from(wav([new Float32Array([-2, 0, 2])], 16000), "base64");
  assert.equal(bytes.toString("ascii", 0, 4), "RIFF");
  assert.equal(bytes.readUInt32LE(4), bytes.length - 8);
  assert.equal(bytes.readUInt32LE(24), 16000);
  assert.equal(bytes.readUInt32LE(40), 6);
  assert.equal(bytes.readInt16LE(44), -32767);
  assert.equal(bytes.readInt16LE(48), 32767);
});

test("only new assistant text plays and a replaced transcript never replays", () => {
  const user = { role: "user", text: "hello", at: "1" };
  const next = { role: "assistant", text: "hi", at: "2" };
  const chat = [user, { ...user, role: "tool" }, next];
  assert.deepEqual(newReplies(chat, stamp(user)), [next]);
  assert.deepEqual(newReplies(chat, stamp(next)), []);
  assert.deepEqual(newReplies(chat, "missing"), []);
});

import { selectInput } from "./voiceAudio.ts";

test("use the configured input even when the default is a virtual camera", () => {
  const mic = { kind: "audioinput", label: "Studio Mic (USB)", deviceId: "usb" };
  const devices = [
    { ...mic, deviceId: "default", label: "Default - Camera" },
    { ...mic, deviceId: "communications", label: "Communications - Studio Mic (USB)" },
    { ...mic, deviceId: "cam", label: "Camera" },
    mic,
  ];
  assert.equal(selectInput(devices, " studio MIC "), "usb");
  assert.equal(selectInput(devices, ""), undefined);
  assert.throws(() => selectInput(devices, "Other"), /unavailable/);
  assert.throws(() => selectInput([...devices, {...mic, deviceId: "duplicate"}], "Studio"), /Multiple/);
  assert.equal(selectInput([...devices, {...mic, deviceId: "other", label: "Studio Mic"}], "Studio Mic"), "other");
});

import { choices, defaults, parseRoute, resolve, setOutput } from "./voiceDevices.ts";

test("outputs are independent of inputs and survive a unique device ID change", () => {
  const devices = [
    { kind: "audiooutput", deviceId: "default", label: "Default" },
    { kind: "audiooutput", deviceId: "headset", label: "Headphones" },
    { kind: "audioinput", deviceId: "mic", label: "Headphones" },
  ];
  assert.deepEqual(choices(devices, "audiooutput"), [{ id: "headset", label: "Headphones" }]);
  assert.equal(resolve(devices, "audiooutput", { id: "old", label: "Headphones" }), "headset");
  assert.throws(() => resolve(devices, "audiooutput", { id: "old", label: "Unavailable" }), /unavailable/);
  assert.throws(() => resolve([...devices, { ...devices[1], deviceId: "other" }], "audiooutput",
    { id: "old", label: "Headphones" }), /unavailable/);
});

test("volume is per playback element and a missing sink API never plays to another device", async () => {
  const audio = { volume: 1 } as HTMLAudioElement;
  const settings = { input: { id: "", label: "" }, output: { id: "", label: "" }, volume: 30 };
  await setOutput(audio, settings);
  assert.equal(audio.volume, 0.3);
  await assert.rejects(setOutput(audio, { ...settings, output: { id: "speaker", label: "Speaker" } }), /cannot switch/);
});

test("missing settings use defaults, unreadable selections require an explicit reset", () => {
  assert.deepEqual(parseRoute(null), defaults);
  assert.deepEqual(parseRoute(JSON.stringify(defaults)), defaults);
  for (const raw of ["", "{", "null", "{}", '{"volume":5,"input":null}']) {
    assert.throws(() => parseRoute(raw));
  }
});

import { beginPreview, captionUpdate, emptyPreview, reconcile, type Message } from "./voiceAudio.ts";

test("partial speech updates one chat bubble, even across an interruption", () => {
  let state = captionUpdate(emptyPreview, {role:"assistant",text:"Part",final:false});
  state = captionUpdate(state, {role:"assistant",text:"Partial",final:false});
  state = captionUpdate(state, {role:"user",text:"Wait",final:false});
  assert.deepEqual(state.rows.map(row=>row.text), ["Partial","Wait"]);
  state = captionUpdate(state, {role:"assistant",text:"Partial",final:true});
  assert.equal(captionUpdate(state).rows.length, 1);
  assert.equal(captionUpdate(state, {role:"user",text:"",final:false}).rows.length, 1);
});

test("saved speech replaces each matching preview once, including repeated phrases", () => {
  const first: Message = {role:"user",text:"again",at:"1",origin:"voice"};
  const next = {...first,at:"2"};
  const say = {role:"user",text:"again",final:true} as const;
  let state = captionUpdate(beginPreview([first]), say);
  state = captionUpdate(state, say);
  assert.equal(reconcile(state,[first]).rows.length,2);
  state = reconcile(state,[first,next]);
  assert.equal(state.rows.length,1);
  assert.equal(reconcile(state,[first,next]).rows.length,1);
  assert.equal(reconcile(state,[first,next,{...first,at:"3"}]).rows.length,0);
});

test("disk may lead either speaker or save two overlapping turns in reverse event order", () => {
  const user = {role:"user", text:"stop", at:"1", origin:"voice"} as const;
  const reply = {role:"assistant", text:"okay", at:"2", origin:"voice"} as const;
  const saved = [user,reply];
  let state = beginPreview([]);
  state = reconcile(state, saved);
  state = captionUpdate(state, {...user, final:false});
  state = captionUpdate(state, {...reply, final:true});
  state = reconcile(state, saved);
  assert.equal(state.rows.length,1);
  assert.equal(state.rows[0].onDisk,true);
  state = captionUpdate(state, {...user, final:true});
  assert.equal(reconcile(state, saved).rows.length,0);
});
