import { test } from "node:test";
import assert from "node:assert/strict";
import { due, loadCalendar, localDay, monthGrid, parseLocal } from "../src/lib/calendar.ts";
import { accountName, currentTarget, levels, linkedMessage } from "../src/lib/linkedChat.ts";
import { count, deviceTotals } from "../src/lib/deviceTotals.ts";

test("the comparison counts each reporting device once and distinguishes missing from zero", () => {
  const mine = {input: 50, output: 10, profiles: {first: {input: 10, output: 2}}};
  assert.deepEqual(deviceTotals([{usage: mine}, {}, {usage: {input: 10, output: 10}}]),
    {total: 80, shares: [75, null, 25]});
  assert.deepEqual(deviceTotals([{usage: {input: 0, output: 0}}]), {total: 0, shares: [0]});
  assert.equal(deviceTotals([{}]).total, null);
  assert.equal(count({ input: -3, output: 10 }), null);
});

test("a plan label never changes which slot is selected", () => {
  assert.equal(currentTarget("codex:2-sample"),"codex2");
  assert.equal(currentTarget("job"),"claude");
  assert.equal(accountName("codex2",["Plus","Pro Lite"]),"Codex Pro Lite");
  assert.equal(accountName("codex1",["Plus","Plus"]),"Codex 1 · Plus");
  assert.equal(accountName("codex2",[]),"Codex 2");
  assert.ok(!levels(true).includes("persistent") && levels(false).includes("persistent"));
});

test("chat cards keep the complete source and isolate the last continuation", () => {
  const meta = {id:"job",name:"Design notes",cwd:"studio",count:2,kind:"continue"};
  const input = "[Hangar chat] "+JSON.stringify(meta)+"\nprior\n[New message]\nolder\n[New message]\nnext";
  const card = linkedMessage(input);
  assert.equal(card?.cwd,"studio");
  assert.equal(card?.text,"next");
  assert.ok(card?.earlier.includes("older"));
  assert.equal(linkedMessage("quote: "+input),null);
  assert.equal(linkedMessage("[Hangar chat] {bad}\nhello"),null);
  assert.equal(linkedMessage(input.replace("job","../other")),null);
  assert.equal(linkedMessage(input.replace("continue","reply"))?.kind,"reply");
});

test("month grids include leap days and cross the year in local time", () => {
  const grid = monthGrid(new Date(2028,1,1));
  assert.equal(grid.length,42);
  assert.equal(grid[0].getDay(),0);
  assert.equal(grid.filter(d=>localDay(d)==="2028-02-29").length,1);
  assert.ok(monthGrid(new Date(2028,11,1)).some(d=>d.getFullYear()===2029));
  assert.equal(parseLocal("2027-02-29","09:00"),null);
  assert.equal(parseLocal("2028-02-29","09:00"),new Date(2028,1,29,9).getTime());
});

test("calendar catches up once, honors snooze and keeps dismissed items silent", () => {
  const event = {id:"event",start:4800000,remind:15,minutes:30,title:"Meeting",notes:""};
  const saved = loadCalendar(JSON.stringify([event]));
  assert.equal(due(saved,3899999).length,0);
  assert.equal(due(saved,3900000).length,1);
  assert.equal(due(saved,8800000).length,1);
  assert.equal(due([{...event,snooze:9000000}],8800000).length,0);
  assert.equal(due([{...event,dismissed:true}],9800000).length,0);
  assert.equal(due([{...event,remind:null}],9800000).length,0);
  assert.throws(()=>loadCalendar('[{"title":"broken"}]'));
});
