import { test, type TestContext } from "node:test";
import assert from "node:assert/strict";
import { chmod, mkdtemp, mkdir, readFile, readdir, stat, unlink, writeFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
	createProfile, importOsdyProfiles, listAccounts, listProfiles, readActiveAccount,
	readStoredCodexCredential, removeProfile, renameProfile,
	saveCurrentAs as saveWithOptions, switchAccount as switchWithOptions, validateProfileName,
} from "../src/account-store.ts";
import type { PiAuthBackend } from "../src/pi-auth-backend.ts";

const codex = (tag: string) => ({ type: "oauth", access: `a.${tag}.c`, refresh: `r-${tag}`, expires: 9e15 });
const auth = (tag: string) => `${JSON.stringify({ "openai-codex": codex(tag), anthropic: { type: "api_key", key: tag } })}\n`;
const authBackend: PiAuthBackend = { async withLockAsync(run) { return (await run(undefined)).result; } };
const saveCurrentAs = (dir: string, name: string) => saveWithOptions(dir, name, { authBackend });
const switchAccount = (dir: string, name: string) => switchWithOptions(dir, name, { authBackend });

async function tempAgent(t: TestContext): Promise<string> {
	const dir = await mkdtemp(join(tmpdir(), "osdy-gentle-"));
	t.after(() => rm(dir, { recursive: true }));
	return dir;
}

const read = (p: string) => readFile(p, "utf8");

test("rejects invalid and reserved profile names", () => {
	for (const bad of ["", "../x", "a b", "default", "Profiles", "-x", "a".repeat(64)])
		assert.throws(() => validateProfileName(bad), /Profile names must use/);
	assert.equal(validateProfileName("Osdy-Work"), "Osdy-Work");
});

test("saveCurrentAs snapshots only signed-in Codex and marks it active", async (t) => {
	const dir = await tempAgent(t);
	const canonical = join(dir, "auth.json");
	const snapshot = join(dir, "osdy-gentle/profiles/Work/auth.json");
	await writeFile(canonical, auth("work"));
	assert.equal(await saveCurrentAs(dir, "Work"), "Work");
	assert.deepEqual(await listProfiles(dir), ["Work"]);
	assert.deepEqual(JSON.parse(await read(snapshot)), { "openai-codex": codex("work") });
	assert.deepEqual(await readActiveAccount(dir), { status: "valid", profile: "Work" });
	assert.equal((await stat(snapshot)).mode & 0o777, 0o600);
	await assert.rejects(saveCurrentAs(dir, "work"), /already exists/);
	assert.equal(await read(canonical), auth("work"));
});

test("save rejects absent or incomplete Codex OAuth without creating an account", async (t) => {
	const dir = await tempAgent(t);
	const canonical = join(dir, "auth.json");
	for (const [document, message] of [
		['{"anthropic":{"type":"api_key","key":"live"}}', "There is no signed-in Codex account to save."],
		['{"openai-codex":{"type":"oauth","access":"incomplete"}}', "Current auth.json contains invalid Codex credentials."],
	]) {
		await writeFile(canonical, document);
		await assert.rejects(saveCurrentAs(dir, "Work"), { message });
		assert.deepEqual(await listProfiles(dir), []);
		assert.deepEqual(await readActiveAccount(dir), { status: "unset" });
		assert.equal(await read(canonical), document);
	}
});

test("switch and save fail closed without an injected Pi auth owner", async (t) => {
	const dir = await tempAgent(t);
	const canonical = join(dir, "auth.json");
	await writeFile(canonical, auth("live"));
	await createProfile(dir, "Home");
	const message = "Pi's auth lock is unavailable; no account changes were made.";
	await assert.rejects(saveWithOptions(dir, "Work"), { message });
	await assert.rejects(switchWithOptions(dir, "Home"), { message });
	assert.equal(await read(canonical), auth("live"));
	assert.deepEqual(await listProfiles(dir), ["Home"]);
	assert.deepEqual(await readActiveAccount(dir), { status: "unset" });
	assert.deepEqual(await readdir(join(dir, "osdy-gentle/profiles/Home")), []);
});

test("switch preserves the live Claude sign-in", async (t) => {
	const dir = await tempAgent(t);
	const canonical = join(dir, "auth.json");
	const live = { ...JSON.parse(auth("work")), other: { type: "api_key", key: "live-other" } };
	const incoming = JSON.parse(auth("home"));
	await writeFile(canonical, JSON.stringify(live));
	await saveCurrentAs(dir, "Work");
	await createProfile(dir, "Home");
	await writeFile(join(dir, "osdy-gentle/profiles/Home/auth.json"), JSON.stringify(incoming));

	assert.deepEqual(await switchAccount(dir, "Home"), { profile: "Home", unchanged: false });
	const switched = JSON.parse(await read(canonical));
	assert.deepEqual(switched.anthropic, live.anthropic);
	assert.deepEqual(switched.other, live.other);
	assert.deepEqual(switched["openai-codex"], incoming["openai-codex"]);
	assert.deepEqual(await readActiveAccount(dir), { status: "valid", profile: "Home" });
});

test("switch reads and commits inside the injected Pi lock without a second backend write", async (t) => {
	const dir = await tempAgent(t);
	const canonical = join(dir, "auth.json");
	await writeFile(canonical, auth("before-lock"));
	await createProfile(dir, "Empty");
	const locked: PiAuthBackend = {
		async withLockAsync(run) {
			await writeFile(canonical, auth("pi-refresh"));
			const result = await run(auth("pi-refresh"));
			assert.deepEqual(Object.keys(result), ["result"]);
			assert.deepEqual(JSON.parse(await read(canonical)), { anthropic: { type: "api_key", key: "pi-refresh" } });
			assert.deepEqual(await readActiveAccount(dir), { status: "valid", profile: "Empty" });
			return result.result;
		},
	};
	const result = await switchWithOptions(dir, "Empty", { authBackend: locked });
	assert.equal(result.profile, "Empty");
	assert.equal(result.unchanged, false);
	assert.equal(await read(result.backup!), auth("pi-refresh"));
});

test("switch refreshes only Codex in an outgoing legacy snapshot", async (t) => {
	const dir = await tempAgent(t);
	const work = join(dir, "osdy-gentle/profiles/Work/auth.json");
	const canonical = join(dir, "auth.json");
	await writeFile(canonical, auth("work"));
	await saveCurrentAs(dir, "Work");
	const legacy = JSON.parse(auth("legacy"));
	await writeFile(work, JSON.stringify(legacy));
	await writeFile(canonical, auth("work-refreshed"));
	await createProfile(dir, "Home");
	await writeFile(join(dir, "osdy-gentle/profiles/Home/auth.json"), auth("home"));

	assert.deepEqual(await switchAccount(dir, "home"), { profile: "Home", unchanged: false });
	assert.deepEqual(JSON.parse(await read(canonical)), { ...JSON.parse(auth("work-refreshed")), "openai-codex": codex("home") });
	assert.deepEqual(JSON.parse(await read(work)), { ...legacy, "openai-codex": codex("work-refreshed") });
	assert.deepEqual(await readActiveAccount(dir), { status: "valid", profile: "Home" });
	const unchanged = await read(canonical);
	assert.deepEqual(await switchAccount(dir, "Home"), { profile: "Home", unchanged: true });
	assert.equal(await read(canonical), unchanged);
});

test("switching to an empty account removes only live Codex", async (t) => {
	const dir = await tempAgent(t);
	await writeFile(join(dir, "auth.json"), auth("work"));
	await saveCurrentAs(dir, "Work");
	await createProfile(dir, "Fresh");
	assert.deepEqual(await switchAccount(dir, "Fresh"), { profile: "Fresh", unchanged: false });
	assert.deepEqual(JSON.parse(await read(join(dir, "auth.json"))), { anthropic: JSON.parse(auth("work")).anthropic });
	assert.deepEqual(await readActiveAccount(dir), { status: "valid", profile: "Fresh" });
});

test("first switch without an active account backs up unowned credentials", async (t) => {
	const dir = await tempAgent(t);
	await writeFile(join(dir, "auth.json"), auth("orphan"));
	await createProfile(dir, "Home");
	await writeFile(join(dir, "osdy-gentle/profiles/Home/auth.json"), auth("home"));
	const result = await switchAccount(dir, "Home");
	assert.ok(result.backup);
	assert.equal(await read(result.backup!), auth("orphan"));
	assert.deepEqual(JSON.parse(await read(join(dir, "auth.json"))), { ...JSON.parse(auth("orphan")), "openai-codex": codex("home") });
});

test("unknown account switch fails and leaves state unchanged", async (t) => {
	const dir = await tempAgent(t);
	await writeFile(join(dir, "auth.json"), auth("work"));
	await saveCurrentAs(dir, "Work");
	await assert.rejects(switchAccount(dir, "Nope"), /Unknown account: Nope/);
	assert.equal(await read(join(dir, "auth.json")), auth("work"));
	assert.deepEqual(await readActiveAccount(dir), { status: "valid", profile: "Work" });
});

test("rename keeps active pointer; remove refuses the active account", async (t) => {
	const dir = await tempAgent(t);
	await writeFile(join(dir, "auth.json"), auth("work"));
	await saveCurrentAs(dir, "Work");
	await createProfile(dir, "Other");
	assert.equal(await renameProfile(dir, "Work", "Job"), "Job");
	assert.deepEqual(await readActiveAccount(dir), { status: "valid", profile: "Job" });
	await assert.rejects(removeProfile(dir, "Job"), /Cannot remove the active account/);
	await assert.rejects(renameProfile(dir, "Other", "job"), /already exists/);
	await removeProfile(dir, "Other");
	assert.deepEqual(await listProfiles(dir), ["Job"]);
});

test("imports Osdy-Pi accounts once, skipping existing names", async (t) => {
	const dir = await tempAgent(t);
	const osdy = await tempAgent(t);
	for (const [name, tag] of [["Ada", "ada"], ["Work", "osdy-work"]]) {
		await mkdir(join(osdy, "osdy-pi/profiles", name), { recursive: true });
		await writeFile(join(osdy, "osdy-pi/profiles", name, "auth.json"), auth(tag));
	}
	await mkdir(join(osdy, "osdy-pi/profiles/Empty"), { recursive: true });
	await writeFile(join(dir, "auth.json"), auth("work"));
	await saveCurrentAs(dir, "Work");

	const first = await importOsdyProfiles(dir, osdy);
	assert.deepEqual(first, { imported: ["Ada", "Empty"], skipped: ["Work"], failed: [], alreadyImported: false });
	assert.equal(await read(join(dir, "osdy-gentle/profiles/Ada/auth.json")), auth("ada"));
	assert.deepEqual(JSON.parse(await read(join(dir, "osdy-gentle/profiles/Work/auth.json"))), { "openai-codex": codex("work") });
	assert.deepEqual(await readdir(join(dir, "osdy-gentle/profiles/Empty")), []);
	assert.equal(await read(join(osdy, "osdy-pi/profiles/Ada/auth.json")), auth("ada"));

	const second = await importOsdyProfiles(dir, osdy);
	assert.equal(second.alreadyImported, true);
});

test("readStoredCodexCredential exposes only the Codex access token", async (t) => {
	const dir = await tempAgent(t);
	await writeFile(join(dir, "auth.json"), auth("work"));
	await saveCurrentAs(dir, "Work");
	const credential = await readStoredCodexCredential(dir, "work");
	assert.deepEqual(credential, { profile: "Work", access: "a.work.c", expires: 9e15 });
	await createProfile(dir, "Empty");
	await assert.rejects(readStoredCodexCredential(dir, "Empty"), /unavailable/);
});

// Claude (anthropic) accounts: one shared name namespace, per-provider active markers.
const claude = (tag: string) => ({ type: "oauth", access: `sk-ant-oat-${tag}`, refresh: `sk-ant-ort-${tag}`, expires: 9e15 });
const both = (codexTag: string, claudeTag: string) => `${JSON.stringify({ "openai-codex": codex(codexTag), anthropic: claude(claudeTag), other: { type: "api_key", key: "live-other" } })}\n`;
const saveClaude = (dir: string, name: string) => saveWithOptions(dir, name, { authBackend, provider: "anthropic" });
const claudeMarker = (dir: string) => join(dir, "osdy-gentle/active-claude-account.json");
const codexMarker = (dir: string) => join(dir, "osdy-gentle/active-account.json");

test("saving a Claude account snapshots only Claude, records its provider and keeps the Codex active account", async (t) => {
	const dir = await tempAgent(t);
	const canonical = join(dir, "auth.json");
	await writeFile(canonical, both("work", "personal"));
	await saveCurrentAs(dir, "Work");
	assert.equal(await saveClaude(dir, "Personal"), "Personal");
	assert.deepEqual(JSON.parse(await read(join(dir, "osdy-gentle/profiles/Personal/auth.json"))), { anthropic: claude("personal") });
	assert.deepEqual(JSON.parse(await read(join(dir, "osdy-gentle/profiles/Personal/provider.json"))), { version: 1, provider: "anthropic" });
	assert.equal((await stat(join(dir, "osdy-gentle/profiles/Personal/provider.json"))).mode & 0o777, 0o600);
	assert.deepEqual(await readdir(join(dir, "osdy-gentle/profiles/Work")), ["auth.json"]);
	assert.deepEqual(await listAccounts(dir), [{ name: "Personal", provider: "anthropic" }, { name: "Work", provider: "openai-codex" }]);
	assert.deepEqual(await readActiveAccount(dir), { status: "valid", profile: "Work" });
	assert.deepEqual(await readActiveAccount(dir, "anthropic"), { status: "valid", profile: "Personal" });
	assert.deepEqual(JSON.parse(await read(codexMarker(dir))), { version: 1, profile: "Work" });
	assert.deepEqual(JSON.parse(await read(claudeMarker(dir))), { version: 1, profile: "Personal" });
	assert.equal(await read(canonical), both("work", "personal"));
	// One shared namespace: a Claude "work" cannot coexist with the Codex "Work".
	await assert.rejects(saveClaude(dir, "work"), { message: "An account named work already exists." });
	await assert.rejects(createProfile(dir, "WORK", "anthropic"), { message: "An account named WORK already exists." });
	assert.deepEqual(await listProfiles(dir), ["Personal", "Work"]);
	assert.deepEqual(await readActiveAccount(dir, "anthropic"), { status: "valid", profile: "Personal" });
	assert.equal(await read(canonical), both("work", "personal"));
});

test("saving Claude rejects an absent, API-key or incomplete Claude sign-in without creating an account", async (t) => {
	const dir = await tempAgent(t);
	const canonical = join(dir, "auth.json");
	for (const [document, message] of [
		[JSON.stringify({ "openai-codex": codex("live") }), "There is no signed-in Claude account to save."],
		['{"anthropic":{"type":"api_key","key":"live"}}', "Current auth.json contains invalid Claude credentials."],
		['{"anthropic":{"type":"oauth","access":"a","refresh":"r"}}', "Current auth.json contains invalid Claude credentials."],
		['{"anthropic":{"type":"oauth","access":"","refresh":"r","expires":1}}', "Current auth.json contains invalid Claude credentials."],
	]) {
		await writeFile(canonical, document);
		await assert.rejects(saveClaude(dir, "Personal"), { message });
		assert.deepEqual(await listProfiles(dir), []);
		assert.deepEqual(await readActiveAccount(dir, "anthropic"), { status: "unset" });
		assert.deepEqual(await readActiveAccount(dir), { status: "unset" });
		assert.equal(await read(canonical), document);
	}
});

test("a Claude switch preserves the live Codex sign-in", async (t) => {
	const dir = await tempAgent(t);
	const canonical = join(dir, "auth.json");
	const personal = join(dir, "osdy-gentle/profiles/Personal/auth.json");
	const team = join(dir, "osdy-gentle/profiles/Team/auth.json");
	await writeFile(canonical, both("work", "personal"));
	await saveCurrentAs(dir, "Work");
	await saveClaude(dir, "Personal");
	await createProfile(dir, "Team", "anthropic");
	await writeFile(team, JSON.stringify({ anthropic: claude("team") }));
	// Pi refreshed the live Claude token after the save.
	await writeFile(canonical, both("work", "personal-refreshed"));

	assert.deepEqual(await switchAccount(dir, "team"), { profile: "Team", unchanged: false });
	assert.deepEqual(JSON.parse(await read(canonical)), { ...JSON.parse(both("work", "personal-refreshed")), anthropic: claude("team") });
	assert.deepEqual(JSON.parse(await read(personal)), { anthropic: claude("personal-refreshed") });
	assert.deepEqual(JSON.parse(await read(team)), { anthropic: claude("team") });
	assert.deepEqual(JSON.parse(await read(join(dir, "osdy-gentle/profiles/Work/auth.json"))), { "openai-codex": codex("work") });
	assert.deepEqual(await readActiveAccount(dir, "anthropic"), { status: "valid", profile: "Team" });
	assert.deepEqual(await readActiveAccount(dir), { status: "valid", profile: "Work" });
	assert.deepEqual((await readdir(join(dir, "osdy-gentle"))).filter((f) => !f.endsWith(".lock")).sort(), ["active-account.json", "active-claude-account.json", "profiles"]);

	// A Codex switch afterwards leaves the live Claude account and its marker alone.
	await createProfile(dir, "Home");
	await writeFile(join(dir, "osdy-gentle/profiles/Home/auth.json"), JSON.stringify({ "openai-codex": codex("home") }));
	assert.deepEqual(await switchAccount(dir, "Home"), { profile: "Home", unchanged: false });
	assert.deepEqual(JSON.parse(await read(canonical)), JSON.parse(both("home", "team")));
	assert.deepEqual(await readActiveAccount(dir, "anthropic"), { status: "valid", profile: "Team" });
	assert.deepEqual(await readActiveAccount(dir), { status: "valid", profile: "Home" });
});

test("switching to an empty Claude account removes only live Claude; the first Claude switch backs up", async (t) => {
	const dir = await tempAgent(t);
	const canonical = join(dir, "auth.json");
	await writeFile(canonical, both("work", "orphan"));
	await saveCurrentAs(dir, "Work");
	assert.equal(await createProfile(dir, "Fresh", "anthropic"), "Fresh");
	assert.deepEqual(await readdir(join(dir, "osdy-gentle/profiles/Fresh")), ["provider.json"]);
	const result = await switchAccount(dir, "Fresh");
	assert.equal(result.profile, "Fresh");
	assert.equal(result.unchanged, false);
	assert.equal(await read(result.backup!), both("work", "orphan"));
	const { anthropic: _removed, ...rest } = JSON.parse(both("work", "orphan"));
	assert.deepEqual(JSON.parse(await read(canonical)), rest);
	assert.deepEqual(await readdir(join(dir, "osdy-gentle/profiles/Fresh")), ["provider.json"]);
	assert.deepEqual(await readActiveAccount(dir, "anthropic"), { status: "valid", profile: "Fresh" });
	assert.deepEqual(await readActiveAccount(dir), { status: "valid", profile: "Work" });
});

test("a Claude switch rejects invalid incoming Claude credentials and changes nothing", async (t) => {
	const dir = await tempAgent(t);
	const canonical = join(dir, "auth.json");
	await writeFile(canonical, both("work", "personal"));
	await saveClaude(dir, "Personal");
	await createProfile(dir, "Bad", "anthropic");
	await writeFile(join(dir, "osdy-gentle/profiles/Bad/auth.json"), '{"anthropic":{"type":"api_key","key":"k"}}');
	await assert.rejects(switchAccount(dir, "Bad"), { message: "Incoming account auth.json contains invalid Claude credentials." });
	assert.equal(await read(canonical), both("work", "personal"));
	assert.deepEqual(JSON.parse(await read(join(dir, "osdy-gentle/profiles/Personal/auth.json"))), { anthropic: claude("personal") });
	assert.deepEqual(await readActiveAccount(dir, "anthropic"), { status: "valid", profile: "Personal" });
	assert.deepEqual(await readActiveAccount(dir), { status: "unset" });
});

test("legacy accounts are Codex; invalid provider metadata fails closed", async (t) => {
	const dir = await tempAgent(t);
	const canonical = join(dir, "auth.json");
	await writeFile(canonical, both("work", "personal"));
	await mkdir(join(dir, "osdy-gentle/profiles/Legacy"), { recursive: true });
	await writeFile(join(dir, "osdy-gentle/profiles/Legacy/auth.json"), both("legacy", "legacy"));
	assert.deepEqual(await listAccounts(dir), [{ name: "Legacy", provider: "openai-codex" }]);
	await mkdir(join(dir, "osdy-gentle/profiles/Odd"));
	await writeFile(join(dir, "osdy-gentle/profiles/Odd/provider.json"), '{"version":1,"provider":"gemini"}');
	await assert.rejects(switchAccount(dir, "Odd"), { message: "Account Odd has invalid provider metadata." });
	await assert.rejects(listAccounts(dir), { message: "Account Odd has invalid provider metadata." });
	assert.equal(await read(canonical), both("work", "personal"));
	assert.deepEqual(await readActiveAccount(dir), { status: "unset" });
	assert.deepEqual(await readActiveAccount(dir, "anthropic"), { status: "unset" });
	// A marker never names an account of the other provider.
	await writeFile(codexMarker(dir), JSON.stringify({ version: 1, profile: "Odd" }));
	await writeFile(claudeMarker(dir), JSON.stringify({ version: 1, profile: "Legacy" }));
	assert.deepEqual(await readActiveAccount(dir), { status: "invalid" });
	assert.deepEqual(await readActiveAccount(dir, "anthropic"), { status: "invalid" });
});

test("rename and remove follow the Claude active marker without touching Codex", async (t) => {
	const dir = await tempAgent(t);
	await writeFile(join(dir, "auth.json"), both("work", "personal"));
	await saveCurrentAs(dir, "Work");
	await saveClaude(dir, "Personal");
	await createProfile(dir, "Spare", "anthropic");
	assert.equal(await renameProfile(dir, "Personal", "Mine"), "Mine");
	assert.deepEqual(await readActiveAccount(dir, "anthropic"), { status: "valid", profile: "Mine" });
	assert.deepEqual(await readActiveAccount(dir), { status: "valid", profile: "Work" });
	assert.deepEqual(await listAccounts(dir), [{ name: "Mine", provider: "anthropic" }, { name: "Spare", provider: "anthropic" }, { name: "Work", provider: "openai-codex" }]);
	await assert.rejects(removeProfile(dir, "Mine"), /Cannot remove the active account/);
	await assert.rejects(renameProfile(dir, "Spare", "work"), /already exists/);
	await removeProfile(dir, "Spare");
	assert.deepEqual(await listAccounts(dir), [{ name: "Mine", provider: "anthropic" }, { name: "Work", provider: "openai-codex" }]);
	assert.deepEqual(JSON.parse(await read(join(dir, "osdy-gentle/profiles/Mine/auth.json"))), { anthropic: claude("personal") });
});

test("S5.1: rename and remove reject a marker for the wrong provider", async (t) => {
	const dir = await tempAgent(t);
	await createProfile(dir, "Work", "anthropic");
	const store = join(dir, "osdy-gentle");
	const meta = join(store, "profiles", "Work", "provider.json");
	const marker = '{"version":1,"profile":"Work"}\n';
	await writeFile(codexMarker(dir), marker);
	const providerBefore = await readFile(meta);
	for (const operation of [
		() => renameProfile(dir, "Work", "Renamed"),
		() => removeProfile(dir, "Work"),
	]) {
		await assert.rejects(operation, { message: "Account Work has contradictory provider evidence." });
		assert.equal(await read(codexMarker(dir)), marker);
		assert.deepEqual(await readFile(meta), providerBefore);
		assert.deepEqual(await readdir(join(store, "profiles")), ["Work"]);
	}
});

test("S5.1/S5.3: lost metadata cannot reclassify the active Claude profile", async (t) => {
	const dir = await tempAgent(t);
	await createProfile(dir, "Work", "anthropic");
	await writeFile(claudeMarker(dir), '{"version":1,"profile":"Work"}\n');
	assert.deepEqual(await listAccounts(dir), [{ name: "Work", provider: "anthropic" }]);
	await unlink(join(dir, "osdy-gentle", "profiles", "Work", "provider.json"));
	const rows = await listAccounts(dir).catch(() => []);
	assert.ok(!rows.some((row) => row.name === "Work" && row.provider === "openai-codex"));
	await assert.rejects(listAccounts(dir), { message: "Account Work has contradictory provider evidence." });
});

/** Every file a contradictory switch must leave byte-for-byte unchanged. */
async function contradictionSetup(t: TestContext, name: string, provider: "openai-codex" | "anthropic", snapshot: object) {
	const dir = await tempAgent(t);
	await writeFile(join(dir, "auth.json"), both("work", "personal"));
	await saveCurrentAs(dir, "Work");
	await saveClaude(dir, "Personal");
	await createProfile(dir, name, provider);
	await writeFile(join(dir, "osdy-gentle/profiles", name, "auth.json"), JSON.stringify(snapshot));
	const paths = [
		join(dir, "auth.json"), codexMarker(dir), claudeMarker(dir),
		join(dir, "osdy-gentle/profiles/Work/auth.json"), join(dir, "osdy-gentle/profiles/Personal/auth.json"),
		join(dir, "osdy-gentle/profiles", name, "auth.json"),
	];
	const snapshotAll = () => Promise.all(paths.map((p) => readFile(p)));
	return { dir, before: await snapshotAll(), snapshotAll };
}

test("switching to a metadata-less account whose snapshot holds only Claude is rejected and changes nothing", async (t) => {
	const { dir, before, snapshotAll } = await contradictionSetup(t, "Lost", "openai-codex", { anthropic: claude("lost") });
	await assert.rejects(switchAccount(dir, "Lost"), { message: "Account Lost has contradictory provider evidence." });
	assert.deepEqual(await snapshotAll(), before);
	assert.deepEqual(await readActiveAccount(dir), { status: "valid", profile: "Work" });
	assert.deepEqual(await readActiveAccount(dir, "anthropic"), { status: "valid", profile: "Personal" });
	assert.equal((await readdir(join(dir, "osdy-gentle"))).includes("backups"), false);
});

test("switching to a Claude-declared account whose snapshot holds Codex is rejected and changes nothing", async (t) => {
	const { dir, before, snapshotAll } = await contradictionSetup(t, "Mixed", "anthropic", { "openai-codex": codex("mixed") });
	await assert.rejects(switchAccount(dir, "Mixed"), { message: "Account Mixed has contradictory provider evidence." });
	assert.deepEqual(await snapshotAll(), before);
	assert.deepEqual(await readActiveAccount(dir), { status: "valid", profile: "Work" });
	assert.deepEqual(await readActiveAccount(dir, "anthropic"), { status: "valid", profile: "Personal" });
	await assert.rejects(listAccounts(dir), { message: "Account Mixed has contradictory provider evidence." });
});

test("legacy metadata-less accounts named only by the Codex marker keep listing and switching as Codex", async (t) => {
	const dir = await tempAgent(t);
	await writeFile(join(dir, "auth.json"), both("work", "personal"));
	await saveCurrentAs(dir, "Work");
	await createProfile(dir, "Empty");
	await createProfile(dir, "Whole");
	await writeFile(join(dir, "osdy-gentle/profiles/Whole/auth.json"), both("whole", "legacy"));
	assert.deepEqual(await listAccounts(dir), [
		{ name: "Empty", provider: "openai-codex" }, { name: "Whole", provider: "openai-codex" }, { name: "Work", provider: "openai-codex" },
	]);
	assert.deepEqual(await switchAccount(dir, "Whole"), { profile: "Whole", unchanged: false });
	assert.deepEqual(JSON.parse(await read(join(dir, "auth.json"))), JSON.parse(both("whole", "personal")));
});

test("a Claude switch whose marker commit fails rolls back live auth, both markers and the outgoing snapshot", async (t) => {
	const dir = await tempAgent(t);
	const canonical = join(dir, "auth.json");
	const store = join(dir, "osdy-gentle");
	const personal = join(store, "profiles/Personal/auth.json");
	await writeFile(canonical, both("work", "personal"));
	await saveCurrentAs(dir, "Work");
	await saveClaude(dir, "Personal");
	await createProfile(dir, "Team", "anthropic");
	await writeFile(join(store, "profiles/Team/auth.json"), JSON.stringify({ anthropic: claude("team") }));
	// Pi refreshed the live Claude token, so the outgoing snapshot would be rotated.
	await writeFile(canonical, both("work", "personal-refreshed"));
	const before = await Promise.all([canonical, codexMarker(dir), claudeMarker(dir), personal].map((p) => readFile(p)));
	// Inside Pi's lock, the store directory stops accepting new files: the marker commit fails.
	const failing: PiAuthBackend = {
		async withLockAsync(run) {
			await chmod(store, 0o500);
			try {
				return (await run(undefined)).result;
			} finally {
				await chmod(store, 0o700);
			}
		},
	};
	await assert.rejects(switchWithOptions(dir, "Team", { authBackend: failing }), /^Error: Account switch failed and was rolled back:/);
	assert.deepEqual(await Promise.all([canonical, codexMarker(dir), claudeMarker(dir), personal].map((p) => readFile(p))), before);
	assert.deepEqual(JSON.parse(await read(join(store, "profiles/Team/auth.json"))), { anthropic: claude("team") });
	assert.deepEqual(await readActiveAccount(dir, "anthropic"), { status: "valid", profile: "Personal" });
	assert.deepEqual(await readActiveAccount(dir), { status: "valid", profile: "Work" });
});

test("readStoredCodexCredential refuses Claude accounts", async (t) => {
	const dir = await tempAgent(t);
	await writeFile(join(dir, "auth.json"), both("work", "personal"));
	await saveClaude(dir, "Personal");
	await writeFile(join(dir, "osdy-gentle/profiles/Personal/auth.json"), both("smuggled", "personal"));
	await assert.rejects(readStoredCodexCredential(dir, "Personal"), { message: "Stored account credentials are unavailable." });
});
