// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import type { LocalAgents } from "../agents/local";
import type { RelaySession } from "../relay/session";
import { channelTemplates, TEMPLATES_KEY } from "./local";
import { namedSetup } from "./named";

const own = "a".repeat(64);
const member = "b".repeat(64);
const archived = "c".repeat(64);

function fixture(sections = [{ id: "s1", name: "Review" }], ready = true) {
  const session = {
    sidebarPreferences: {
      writable: true,
      refresh: vi.fn(async () => {}),
      snapshot: () =>
        ready
          ? { status: "ready", data: { sections, assignments: {} } }
          : { status: "error", error: "offline" },
    },
    channelKit: {
      refresh: vi.fn(async () => {}),
      snapshot: () => ({ status: "ready", entries: [] }),
    },
    agentChoices: {
      refresh: vi.fn(async () => {}),
      snapshot: () => ({
        templates: {
          status: "ready",
          complete: true,
          identities: [own, member].map((pubkey) => ({
            pubkey,
            name: "A",
            managed: true,
          })),
        },
        identities: [],
        archives: { status: "ready", archived: [] },
      }),
    },
    channels: { list: () => ({ status: "ready", channels: [] }) },
  } as unknown as RelaySession;
  const local = {
    snapshot: () => ({
      status: "ready",
      agents: [],
      teams: [{ id: "t1", members: [member, archived] }],
    }),
    refresh: vi.fn(async () => {}),
  } as unknown as LocalAgents;
  return { session, local };
}

afterEach(() => localStorage.removeItem(TEMPLATES_KEY));

it("applies a template by name, with its teams' available members, in the named section", async () => {
  const { id } = channelTemplates.save({
    name: "Buzz Team",
    teams: ["t1"],
    agents: [own],
    canvas: "Hi",
  });
  const { session, local } = fixture();
  expect(
    await namedSetup(session, local, {
      section: "review",
      template: " buzz team ",
    }),
  ).toEqual({
    groupId: "s1",
    templateId: id,
    canvas: "Hi",
    agents: [own, member],
  });
  expect(await namedSetup(session, local, { template: id })).toMatchObject({
    groupId: "",
    templateId: id,
  });
});

it("rejects a missing or ambiguous choice with a code, and a failed read without one", async () => {
  channelTemplates.save({ name: "Dup", teams: [], agents: [], canvas: "" });
  channelTemplates.save({ name: "dup", teams: [], agents: [], canvas: "" });
  const { session, local } = fixture([
    { id: "s1", name: "Review" },
    { id: "s2", name: "review" },
  ]);
  await expect(
    namedSetup(session, local, { template: "Gone" }),
  ).rejects.toMatchObject({ code: "template_not_found" });
  await expect(
    namedSetup(session, local, { template: "dup" }),
  ).rejects.toMatchObject({ code: "template_ambiguous" });
  await expect(
    namedSetup(session, local, { section: "Review" }),
  ).rejects.toMatchObject({ code: "section_ambiguous" });
  await expect(
    namedSetup(session, local, { section: "Other" }),
  ).rejects.toMatchObject({ code: "section_not_found" });
  const offline = fixture(undefined, false);
  const failed = await namedSetup(offline.session, offline.local, {
    section: "Review",
  }).catch((e: unknown) => e);
  expect(failed).toBeInstanceOf(Error);
  expect((failed as { code?: string }).code).toBeUndefined();
});
