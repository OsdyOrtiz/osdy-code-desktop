// Osdy Code Desktop: the `browser` tool. Agents drive pages in the app's own
// browser (cards and workspace tabs) through `gentle-browser`,
// the app's command; a screenshot comes back as an image the conversation
// shows. Written by the app; edits here are overwritten.
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { StringEnum } from "@earendil-works/pi-ai";
import { Type } from "typebox";
import { execFile } from "node:child_process";
import { promises as fs } from "node:fs";

// The app's executable, filled in when the app writes this file.
const APP = __GENTLE_APP__;

const coordinate = Type.Number({ minimum: 0, maximum: 1 });
const rect = { x: coordinate, y: coordinate, w: coordinate, h: coordinate };
const point = Type.Tuple([coordinate, coordinate]);

const ACTIONS = ["click", "fill", "type", "press", "select", "check", "uncheck", "hover", "focus", "scroll"];
const OPS = [
	"open", "tabs", "goto", "back", "forward", "reload", "state", "eval", "snapshot",
	...ACTIONS, "wait", "screenshot", "pick", "close", "release",
];

type Json = Record<string, unknown>;

/** Runs one operation in the app; its `{ok}` or `{error}` answer. */
function run(op: Json, signal?: AbortSignal): Promise<Json> {
	const { promise, resolve, reject } = Promise.withResolvers<Json>();
	execFile(APP, ["--browser", "--json", JSON.stringify(op)], { signal, maxBuffer: 32 << 20 }, (error, stdout, stderr) => {
		const text = stdout.trim();
		if (text) {
			try {
				return resolve(JSON.parse(text) as Json);
			} catch {}
		}
		reject(new Error(stderr.trim() || error?.message || "gentle-browser gave no answer"));
	});
	return promise;
}

export default function gentleBrowser(pi: ExtensionAPI) {
	const pairedTab = process.env.GENTLE_BROWSER_TAB;
	const canRecord = Boolean(pairedTab && process.env.GENTLE_BROWSER_MANUAL_GRANT);
	pi.registerTool({
		name: "browser",
		label: "Browser",
		promptGuidelines: canRecord ? [__BROWSER_MANUAL_SKILL__] : [],
		description:
			"Drive a web page in Osdy Code Desktop or its dedicated external Chrome window. " +
			"open {url, name?, profile?, hidden?} opens a page (named so later calls find it; profile agent by default, shared for the user's sign-ins). Omit profile when opening a page in an external manual tab; it uses its dedicated profile. " +
			"open {url?, external: true} opens the external Chrome window in a new browser tab (in this conversation's paired tab, if any) and answers its tab name; drive it with the same ops on that tab. One external window runs at a time. " +
			"tabs lists cards and workspace browser tabs; address a browser tab by its tab-<pane id> name. snapshot {tab, text?, root?} is an outline with refs (e12) to act on. " +
			"click / hover / focus / check / uncheck {tab, target}; fill {tab, target, text}; type {tab, target?, text}; select {tab, target, text: option}; " +
			"press {tab, text: keys like Enter or Meta+a}; scroll {tab, target?, dy?}; wait {tab, target, gone?, timeout?}; " +
			"goto {tab, url}; back / forward / reload / state {tab}; eval {tab, js} (an expression, or statements with return; awaited); " +
			"screenshot {tab} shows you the page; pick {tab} waits for the user to click an element; release {tab} hands it back; close {tab}. " +
			"Targets: a ref (e12), text/<text>, aria/[role/]<name>, xpath/<path>, or CSS. Take a snapshot after the page changes; refs go stale. " +
			"A link or form that loads a new page answers with that page (navigated: true); a single-page app may change a moment after the answer, so wait for what you expect before reading it." +
			(pairedTab
				? ` This conversation is paired with browser tab ${pairedTab}: omit tab to act on it, and open {url} without a name loads the URL in it ` +
					"instead of opening a new card. Don't use gentle-open here: it opens a separate card."
				: "") +
			(canRecord
				? " Manual operations require Generate manual to open the tab’s external browser. Call begin_process {title, description} once per process and use its process_id on each step. " +
					"Before each meaningful action, call capture_step {instruction, target?, process_id?} with the actual control as target (click, fill, type, select, check or uncheck). " +
					"capture_step saves the original viewport and returns ok (step ID), dimensions [width, height] (null without an image), and normalized target_rect (null without a mark). If mark_skipped names a fixable issue, e.g. outside_viewport, fix it and capture again before acting. " +
					"When a mark exists, use annotate_step {step_id, crop: suggested_crop, marks} for busy screens or small or ambiguous targets: include target_rect and an arrow pointing to it from free space. On simple screens keep the automatic rectangle without crop or arrow. " +
					"annotate_step replaces both crop and marks, so always include the target rectangle. Omit crop or pass empty marks to clear them. The crop and up to 16 marks use 0..1 coordinates on the original image. " +
					"Pass the latest capture ID as step_id to the next click, fill, press, select, check or uncheck. Use fill instead of type when possible to pair text entry. Unknown, consumed, or foreign IDs are rejected as not_found without acting. " +
					"A successful paired action returns step: {id, paired}; paired: false means the step stays pending. Never replace its image with a post-action screenshot. " +
					"record_step {target, instruction, process_id?} is an optional strict shortcut and needs a stable top-document selector, not an e12 ref."
				: ""),
		parameters: Type.Object({
			op: StringEnum(canRecord ? [...OPS, "begin_process", "capture_step", "annotate_step", "record_step"] : OPS, { description: "What to do" }),
			...(canRecord ? {
				title: Type.Optional(Type.String({ description: "begin_process: process title (up to 256 UTF-8 bytes)" })),
				description: Type.Optional(Type.String({ description: "begin_process: process description (up to 4096 UTF-8 bytes)" })),
				process_id: Type.Optional(Type.Integer({ minimum: 1, description: "Process ID from begin_process; required for capture_step and record_step when there are multiple processes" })),
				instruction: Type.Optional(Type.String({ description: "capture_step or record_step: the instruction to show in the manual" })),
				step_id: Type.Optional(Type.String({ description: "The step ID to annotate or pair with the next click, fill, press, select, check or uncheck" })),
				crop: Type.Optional(Type.Object(rect, { description: "annotate_step: crop in original-image coordinates" })),
				marks: Type.Optional(Type.Array(Type.Union([
					Type.Object({ kind: Type.Literal("rect"), ...rect }),
					Type.Object({ kind: Type.Literal("arrow"), from: point, to: point }),
				]), { maxItems: 16, description: "annotate_step: replacement highlights (required; can be empty)" })),
			} : {}),
			tab: Type.Optional(Type.String({ description: "The page identifier from tabs: a card name or number, or tab-<pane id>" })),
			url: Type.Optional(Type.String()),
			name: Type.Optional(Type.String({ description: "open: the page's name" })),
			profile: Type.Optional(Type.String({ description: "open: agent, shared, private, repo:<path>, session:<id>, or a profile name; omit for an external manual tab" })),
			hidden: Type.Optional(Type.Boolean({ description: "open: keep the app page out of sight (still live); does not hide the external manual browser" })),
			external: Type.Optional(Type.Boolean({ description: "open: use the dedicated external Chrome window instead of an app page" })),
			target: Type.Optional(Type.String(canRecord ? { description: "For capture_step, target the actual control before each meaningful action" } : {})),
			text: Type.Optional(Type.String({ description: "fill/type text, select option, press keys" })),
			js: Type.Optional(Type.String()),
			dy: Type.Optional(Type.Number()),
			gone: Type.Optional(Type.Boolean()),
			timeout: Type.Optional(Type.Number({ description: "wait: seconds (10 by default)" })),
			root: Type.Optional(Type.String({ description: "snapshot: only under this target" })),
			nodes: Type.Optional(Type.Number({ description: "snapshot: most elements to list" })),
		}),
		async execute(_id, p, signal) {
			const tab = p.tab ?? (pairedTab || undefined);
			const op: Json = ACTIONS.includes(p.op)
				? { op: "act", action: p.op, tab, target: p.target, text: p.text, dy: p.dy, step_id: "step_id" in p ? p.step_id : undefined }
				: p.op === "open"
					? // In a browser tab's chat, an unnamed open loads in that tab.
						{ op: "open", url: p.url, name: p.name ?? (pairedTab || undefined), profile: p.profile, show: !p.hidden, external: p.external }
					: p.op === "tabs"
						? { ...p, op: p.op }
						: (p.op === "capture_step" || p.op === "record_step") && "instruction" in p
							? { op: p.op, tab, target: p.target, instruction: p.instruction, process_id: "process_id" in p ? p.process_id : undefined }
							: { ...p, op: p.op, tab };
			delete op.hidden;
			const answer = await run(op, signal);
			if (answer.error) throw new Error(JSON.stringify(answer.error));
			const ok = (answer.ok ?? {}) as Json;
			if (p.op === "screenshot" && typeof ok.path === "string") {
				const data = (await fs.readFile(ok.path)).toString("base64");
				await fs.rm(ok.path, { force: true });
				return {
					content: [
						{ type: "text", text: `Screenshot of ${tab} (${ok.width}×${ok.height})` },
						{ type: "image", data, mimeType: "image/png" },
					],
					details: undefined,
				};
			}
			const text = p.op === "capture_step"
				? JSON.stringify(answer, null, 1)
				: typeof ok === "string" ? ok : JSON.stringify(ok, null, 1);
			return { content: [{ type: "text", text }], details: undefined };
		},
	});
}
