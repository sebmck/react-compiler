import { AsyncLocalStorage } from "node:async_hooks";
import { describe, expect, it } from "vitest";

import { transformSync } from "../index";

type Action = { name: string };
type Context = { action: Action; state: "started" | "paused" | "resumed" } | null;

function transform(source: string, filename = "actions.mjs"): string {
  const { code, errors } = transformSync(filename, source, {
    asyncActions: true,
    reactCompiler: false,
  });
  expect(errors).toEqual([]);
  return code;
}

/** Runs code with React's part of it. `AsyncLocalStorage` knows the right Action. */
async function run(code: string) {
  const storage = new AsyncLocalStorage<Action | null>();
  const events: string[] = [];
  const wrong: string[] = [];
  let current: Action | null = null;

  const runtime = {
    captureAction: (): Context => current && { action: current, state: "started" },
    pauseAction(context: Context, value: unknown) {
      if (context !== null) {
        // The part before the first `await` belongs to the caller.
        if (context.state === "resumed") current = null;
        context.state = "paused";
      }
      return value;
    },
    resumeAction(context: Context, value: unknown) {
      if (context !== null && context.state === "paused") {
        current = context.action;
        context.state = "resumed";
      }
      return value;
    },
  };
  const check = (name: string) => {
    const expected = storage.getStore() ?? null;
    events.push(name);
    if (current !== expected) {
      wrong.push(`${name} has ${current?.name ?? "none"} and not ${expected?.name ?? "none"}`);
    }
  };
  const start = (name: string, callback: () => unknown) => {
    const previous = current;
    const action = { name };
    current = action;
    try {
      return storage.run(action, callback);
    } finally {
      current = previous;
    }
  };
  const later = (value?: unknown, ticks = 1): Promise<unknown> =>
    ticks === 0 ? Promise.resolve(value) : Promise.resolve().then(() => later(value, ticks - 1));
  const fail = async (ticks = 1) => {
    await later(undefined, ticks);
    throw new Error("failed");
  };
  const uncompiled = async (value: unknown, callback: () => void) => {
    await null;
    callback();
    await null;
    return value;
  };
  async function* items(count: number) {
    for (let i = 0; i < count; i++) {
      await null;
      yield i;
    }
  }

  const body = code
    .replace(
      /import \{([^}]*)\} from "react\/compiler-runtime";/,
      (_, names: string) => `const {${names.replaceAll(" as ", ": ")}} = runtime;`,
    )
    .replace("export default", "return");
  // oxlint-disable-next-line no-new-func -- The transformed code has to run here.
  const main = new Function(
    "runtime",
    "set",
    "start",
    "later",
    "fail",
    "items",
    "uncompiled",
    body,
  )(runtime, check, start, later, fail, items, uncompiled);
  // Nothing may be left when no code of an Action runs.
  let isDone = false;
  const leaks: string[] = [];
  const watch = (async () => {
    while (!isDone) {
      await null;
      if (current !== null) leaks.push(current.name);
    }
  })();

  try {
    await main();
    await later(undefined, 50);
  } finally {
    isDone = true;
    await watch;
  }
  return { events, wrong, leaks };
}

async function expectActions(source: string) {
  const code = transform(source);
  expect(code).toContain("captureAction");
  const before = await run(source);
  const after = await run(code);
  expect(after).toEqual({ events: before.events, wrong: [], leaks: [] });
  expect(before.wrong).not.toEqual([]);
}

describe("asyncActions", () => {
  it("prints a small change", () => {
    expect(
      transform(`startTransition(async () => {
  await save();
  setDone(true);
});`),
    ).toMatchInlineSnapshot(`
      "import { captureAction as _captureAction, pauseAction as _pauseAction, resumeAction as _resumeAction } from "react/compiler-runtime";
      startTransition(async () => {
      	const _action = _captureAction();
      	try {
      		_resumeAction(_action, await _pauseAction(_action, save()));
      		setDone(true);
      	} finally {
      		_pauseAction(_action);
      	}
      });
      "
    `);
  });

  it.each<[string, string]>([
    [
      "awaits twice",
      `export default () => start("a", async () => {
        set("1"); await later(); set("2"); await later(0, 3); set("3");
      })`,
    ],
    [
      "throws after an await",
      `export default async () => {
        const promise = start("a", async () => { await later(); set("before"); throw 1; });
        await promise.catch(() => set("outside"));
        await start("b", async () => { await later(); set("next Action"); });
      }`,
    ],
    [
      "finishes in the other order",
      `export default async () => {
        const slow = start("slow", async () => { await later(0, 9); set("slow 1"); await later(); set("slow 2"); });
        const fast = start("fast", async () => { await later(); set("fast 1"); await later(); set("fast 2"); });
        await fast; set("between"); await slow; set("outside");
      }`,
    ],
    [
      "sets the Action before the rest of an expression",
      `const pair = (a, b) => { set("pair " + a + b); return a; };
      export default () => start("a", async () => {
        set(await later("argument"));
        pair(await later(1), (set("second"), await later(2)));
        const object = { a: await later("a"), b: set("property") };
        const text = \`\${await later("t")}\${set("template")}\`;
        (await later()) || set("or");
        (await later(set))("callee");
        const [c = (set("default"), await later("c"))] = [];
        if (await later(true)) set("condition");
      })`,
    ],
    [
      "keeps overlapping Actions apart",
      `export default async () => {
        const action = (name, ticks) => start(name, async () => {
          set(name + 1);
          await later(0, ticks);
          set(name + 2);
          await later(0, ticks);
          set(name + 3);
        });
        await Promise.all([action("a", 1), action("b", 2), action("c", 1)]);
        set("outside");
      }`,
    ],
    [
      "follows calls of other async functions",
      `async function save(name) { set(name + 1); const id = await later(name); set(id + 2); return id; }
      const nested = async (name) => (set("n1"), await save(await save(name)) + (set("n2"), ""));
      export default () => start("a", async () => { set(await nested("x")); await save("y"); set("end"); })`,
    ],
    [
      "doesn't touch the Action of the caller",
      `async function helper() { await later(); set("helper"); }
      export default async () => {
        let promise;
        start("a", () => { promise = helper(); set("after the call"); });
        set("outside");
        await promise;
      }`,
    ],
    [
      "resumes when an await throws",
      `export default () => start("a", async () => {
        try { await fail(); } catch (error) { set("catch " + error.message); }
        try { try { await fail(2); } finally { set("finally"); } } catch { set("outer"); }
        try { await later(); throw 1; } catch { set("thrown after"); await later(); set("in catch"); } finally { set("last"); }
        try { throw 1; } catch { set("no await"); }
        set("end");
      })`,
    ],
    [
      "clears the Action when a function throws",
      `export default async () => {
        await start("a", async () => { await later(); set("a"); throw 1; }).catch(() => {});
        await start("b", async () => { await fail(); }).catch(() => {});
        set("outside");
      }`,
    ],
    [
      "handles for await loops",
      `export default () => start("a", async () => {
        for await (const i of items(3)) { if (i === 1) continue; set("item " + i); await later(); set("later " + i); }
        set("after the loop");
        for await (const i of items(3)) { set("again " + i); if (i === 1) break; }
        set("after break");
        try { for await (const i of items(2)) { set("throws"); throw i; } } catch { set("caught"); }
        const first = async () => { for await (const i of items(2)) return set("return"), i; };
        await first();
        inner: for (const i of [1, 2]) { await later(); set("labeled " + i); continue inner; }
        set("end");
      })`,
    ],
    [
      "handles Actions that start in others",
      `export default () => start("a", async () => {
        await later();
        const promise = start("b", async () => { set("b1"); await later(0, 3); set("b2"); });
        set("a after b started");
        await later();
        set("a while b runs");
        await promise;
        set("a after b");
      })`,
    ],
    [
      "handles methods, this and arguments",
      `const object = { name: "o", async save() { await later(); set(this.name + arguments.length); } };
      class Store { name = "s"; async save(a = later("d")) { set(await a); set(this.name); }
        static async create() { await later(); set("static"); return new this(); } }
      export default () => start("a", async function () { await object.save(1, 2); await (await Store.create()).save(); set("end"); })`,
    ],
  ])("%s", (_, source) => expectActions(source));

  it("comes back after a function that isn't compiled", async () => {
    const { events, wrong, leaks } = await run(
      transform(`export default () => start("a", async () => {
        const id = await uncompiled("x", () => set("callback"));
        set("after " + id);
        try { await uncompiled("y", () => { throw 1; }); } catch { set("caught"); }
      })`),
    );
    expect(events).toEqual(["callback", "after x", "caught"]);
    // Nothing sets the Action again after the `await` in there.
    expect(wrong).toEqual(["callback has none and not a"]);
    expect(leaks).toEqual([]);
  });

  it("does nothing without an Action", async () => {
    const source = `export default async () => { set("a"); await later(); set("b"); }`;
    const result = await run(transform(source));
    expect(result).toEqual({ events: ["a", "b"], wrong: [], leaks: [] });
  });

  it.each([
    "async function* a() { await b; yield c; }",
    "async () => { await using a = b; }",
    "async () => { a: for (const b of c) for await (const d of e) continue a; }",
    "async () => { a: for await (const b of c) for (const d of e) continue a; }",
    'async function a() { "use server"; await b; }',
    '"use server"; async function a() { await b; }',
    "async () => { b(); }",
    "async () => { const a = () => 1; return a; }",
    "await a;",
  ])("leaves alone: %s", (source) => {
    expect(transform(source)).toBe(
      transformSync("actions.mjs", source, { reactCompiler: false }).code,
    );
  });

  it("avoids names that are used", () => {
    const code = transform("async (_action) => { await _pauseAction(_action, _action2); };");
    expect(code).toContain("const _action3 = _captureAction()");
    expect(code).toContain("pauseAction as _pauseAction2");
  });

  // A file without imports and exports is a script, as it is for React Compiler.
  it.each(["actions.cjs", "actions.js"])("uses require in scripts: %s", (filename) => {
    const code = transform("module.exports = async () => { await a; };", filename);
    expect(code).toContain('= require("react/compiler-runtime")');
    expect(code).not.toContain("import ");
  });

  it("works for random functions", async () => {
    const count = Number(process.env["ACTION_SEEDS"] ?? 200);
    for (let seed = 1; seed <= count; seed++) {
      const source = createProgram(seed);
      const code = transform(source);
      // oxlint-disable-next-line no-await-in-loop -- The programs would mix their events.
      const [before, after] = [await run(source), await run(code)];
      expect({ seed, source, ...after }).toEqual({
        seed,
        source,
        events: before.events,
        wrong: [],
        leaks: [],
      });
    }
  });
});

function createProgram(seed: number): string {
  let state = seed * 7919 + 1;
  let id = 0;
  const random = (max: number) => (state = (state * 48_271) % 2_147_483_647) % max;
  const value = (depth: number): string => {
    switch (random(depth > 3 ? 3 : 7)) {
      case 0:
        return `later(${++id}, ${random(4)})`;
      case 1:
        return `${++id}`;
      case 2:
        return `(set("v${++id}"), later())`;
      case 3:
        return `f${random(3)}(n - 1)`;
      case 4:
        return `start("s${++id}", async () => { ${block(depth + 1)} })`;
      case 5:
        return `(async () => ${random(2) === 0 ? `(await ${value(depth + 1)}, set("e${++id}"))` : `{ ${block(depth + 1)} }`})()`;
      default:
        return `Promise.all([${value(depth + 1)}, ${value(depth + 1)}])`;
    }
  };
  const statement = (depth: number): string => {
    switch (random(depth > 3 ? 4 : 10)) {
      case 0:
      case 1:
        return `await ${value(depth)};`;
      case 2:
      case 3:
        return `set("${++id}");`;
      case 4:
        return `try { ${block(depth + 1)} if (n % 2) await fail(${random(3)}); ${block(depth + 1)} } catch { ${block(depth + 1)} }`;
      case 5:
        return `try { ${block(depth + 1)} } finally { ${block(depth + 1)} }`;
      case 6:
        return `for await (const i of items(${random(3)})) { ${block(depth + 1)} ${["", "break;", "continue;", "if (i) return i;"][random(4)]} }`;
      case 7:
        return `for (let i = 0; i < 2; i++) { ${block(depth + 1)} }`;
      case 8:
        return `if (n % 2) { ${block(depth + 1)} } else { ${block(depth + 1)} }`;
      default:
        return random(2) === 0 ? `set(typeof (await ${value(depth)}));` : "if (n === 1) throw n;";
    }
  };
  const block = (depth: number): string =>
    Array.from({ length: 1 + random(3) }, () => statement(depth)).join(" ");
  const functions = [0, 1, 2].map(
    (i) => `async function f${i}(n) { if (n <= 0) return; ${block(1)} }`,
  );
  return `${functions.join("\n")}
export default async () => {
  await Promise.allSettled([start("a", () => f0(2)), start("b", () => f1(2)), f2(2)]);
  set("outside");
};`;
}
