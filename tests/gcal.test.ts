import { afterEach, test } from "node:test";
import assert from "node:assert/strict";
import { dueGoogle, googleEvents, googleLink, loadMarks, withMark, type GcalRow } from "../src/lib/gcal.ts";
import type { Appointment } from "../src/lib/calendar.ts";

const zone = process.env.TZ;
afterEach(() => {
  if (zone === undefined) delete process.env.TZ;
  else process.env.TZ = zone;
});

const cal = { id: "c", name: "Sam", on: true, primary: true, since: 0 };
const work = { id: "w", name: "Work", on: true, primary: false, since: 0 };
const row = (r: Partial<GcalRow>): GcalRow => ({ id: "a", calendar: "c", title: "Dentist", notes: "", place: "", link: "", start: "2027-01-05T09:00:00-08:00", end: "2027-01-05T10:00:00-08:00", all_day: false, remind: 30, ...r });
const read = (rows: GcalRow[], calendars = [cal, work]) => googleEvents({ calendars, events: rows });
const MIN = 60_000;

test("a timed event is the same moment everywhere, on that place's own day", () => {
  for (const [tz, day] of [["America/Los_Angeles", "2027-01-05"], ["Asia/Tokyo", "2027-01-06"], ["UTC", "2027-01-05"]]) {
    process.env.TZ = tz;
    const [e] = read([row({})]);
    assert.equal(e.start, Date.UTC(2027, 0, 5, 17), tz);
    assert.deepEqual(e.days, [day], tz);
  }
});

test("an all-day event keeps its dates in every time zone, also over a clock change", () => {
  for (const tz of ["America/Los_Angeles", "Pacific/Auckland", "UTC", "America/Sao_Paulo"]) {
    process.env.TZ = tz;
    const [e] = read([row({ all_day: true, start: "2027-03-13", end: "2027-03-16" })]);
    assert.deepEqual(e.days, ["2027-03-13", "2027-03-14", "2027-03-15"], tz);
    assert.equal(new Date(e.start).getHours(), 0, tz);
  }
});

test("past midnight shows on both days; ending at midnight doesn't add one", () => {
  process.env.TZ = "UTC";
  assert.deepEqual(read([row({ start: "2027-01-05T22:00:00Z", end: "2027-01-06T01:00:00Z" })])[0].days, ["2027-01-05", "2027-01-06"]);
  assert.deepEqual(read([row({ start: "2027-01-05T22:00:00Z", end: "2027-01-06T00:00:00Z" })])[0].days, ["2027-01-05"]);
  assert.deepEqual(read([row({ start: "2027-01-05T22:00:00Z", end: "2027-01-05T22:00:00Z" })])[0].days, ["2027-01-05"]);
});

test("calendars that are off and times that can't be read are left out", () => {
  assert.equal(read([row({})], [{ ...cal, on: false }]).length, 0);
  assert.equal(read([row({ start: "soon" }), row({ all_day: true, start: "2027-1-5" })]).length, 0);
  assert.deepEqual(googleEvents(null), []);
});

test("each day of a repeating event reminds on its own, once", () => {
  const events = read([row({ id: "r_1" }), row({ id: "r_2", start: "2027-01-06T09:00:00-08:00", end: "2027-01-06T10:00:00-08:00" })]);
  const at = events[0].start - 30 * MIN;
  assert.deepEqual(dueGoogle(events, [], {}, at - 1), []);
  assert.deepEqual(dueGoogle(events, [], {}, at).map((e) => e.key), [events[0].key]);
  let marks = withMark({}, events[0], { snooze: at + 10 * MIN }, at);
  assert.equal(dueGoogle(events, [], marks, at + 9 * MIN).length, 0);
  assert.equal(dueGoogle(events, [], marks, at + 10 * MIN).length, 1);
  marks = withMark(marks, events[0], { dismissed: true }, at);
  assert.equal(dueGoogle(events, [], marks, at + 60 * MIN).length, 0);
  assert.deepEqual(dueGoogle(events, [], marks, at + 24 * 60 * MIN).map((e) => e.key), [events[1].key]);
});

test("one thing never reminds twice", () => {
  const events = read([row({}), row({ calendar: "w", title: " dentist ", start: "2027-01-05T17:00:00Z", remind: 10 })]);
  const now = events[0].start;
  const once = dueGoogle(events, [], {}, now);
  assert.equal(once.length, 1);
  assert.equal(dueGoogle(events, [], withMark({}, once[0], { dismissed: true }, now), now).length, 0);
  const own: Appointment = { id: "x", title: "Dentist", start: now, minutes: 60, notes: "", remind: 15, dismissed: true };
  assert.equal(dueGoogle(events, [own], {}, now).length, 0);
  assert.equal(dueGoogle(events, [{ ...own, remind: null }], {}, now).length, 1);
});

test("old events and ones from before the calendar was on stay quiet", () => {
  const start = Date.UTC(2027, 0, 5, 17);
  assert.equal(dueGoogle(read([row({})]), [], {}, start + 23 * 60 * MIN).length, 1);
  assert.equal(dueGoogle(read([row({})]), [], {}, start + 24 * 60 * MIN).length, 0);
  assert.equal(dueGoogle(read([row({})], [{ ...cal, since: start + 1 }]), [], {}, start + 2).length, 0);
  assert.equal(dueGoogle(read([row({ remind: null })]), [], {}, start).length, 0);
});

test("marks: damaged storage is empty, old ones go", () => {
  for (const bad of [null, "", "{", "[]", "null", '{"a":1}']) assert.deepEqual(loadMarks(bad), {});
  const [e] = read([row({})]);
  const old = { gone: { start: e.start - 3 * 24 * 60 * MIN, dismissed: true } };
  assert.deepEqual(Object.keys(withMark(old, e, { dismissed: true }, e.start)), [e.key]);
});

test("only Google's own pages open", () => {
  assert.equal(googleLink("https://www.google.com/calendar/event?eid=x"), "https://www.google.com/calendar/event?eid=x");
  for (const bad of ["http://www.google.com/x", "https://google.com.example.com/", "https://www.google.com@example.com/", "javascript:alert(1)", ""]) assert.equal(googleLink(bad), null);
});
