/**
 * `createTemplate` for a React version that doesn't have it. It creates the normal
 * element, and checks that every hole leads to its value. React fills the holes without
 * looking at the element, so a wrong hole would otherwise not be noticed here.
 */

import type { ReactElement } from "react";

type Hole = [path: number[], kind: 0 | 1 | 2 | 3, type: string, name: string];
type Element = ReactElement<Record<string, unknown>>;

const TEXT_CONTENT = 0;
const TEXT_NODE = 1;
const HANDLER = 3;

function canFillHole(kind: number, value: unknown): boolean {
  switch (kind) {
    case TEXT_CONTENT:
    case TEXT_NODE:
      return typeof value === "number" || (typeof value === "string" && value !== "");
    case HANDLER:
      return value == null || typeof value === "function";
    default:
      return true;
  }
}

/** The children that have a DOM node. */
function childNodes(element: Element): unknown[] {
  return [element.props["children"]]
    .flat()
    .filter((child) => child != null && typeof child !== "boolean" && child !== "");
}

function checkHole(root: Element, [path, kind, type, name]: Hole, value: unknown): void {
  const fail = (reason: string) => {
    throw new Error(`Hole ${JSON.stringify([path, kind, type, name])} is wrong: ${reason}`);
  };
  let parent = root;
  let node: unknown = root;
  for (let i = 0; i < path.length; i += 2) {
    parent = node as Element;
    const nodes = childNodes(parent);
    if (nodes.length !== path[i + 1]) fail(`there are ${nodes.length} nodes`);
    node = nodes[path[i]!];
  }
  const element = (kind === TEXT_NODE ? parent : node) as Element;
  if (element.type !== type) fail(`the element is ${String(element.type)}`);
  const found =
    kind === TEXT_NODE ? node : element.props[kind === TEXT_CONTENT ? "children" : name];
  if (!Object.is(found, value)) fail(`it has ${String(found)} and not ${String(value)}`);
}

export function createTemplate(
  type: string,
  render: (values: unknown[], key: unknown) => Element,
  holes: Hole[],
): (key: unknown, values: unknown[]) => Element {
  return (key, values) => {
    const element = render(values, key);
    if (element.type !== type) throw new Error(`The template is for ${type}`);
    if (values.length !== holes.length) throw new Error("Each hole needs a value");
    // React uses the normal element if a value doesn't fit.
    if (holes.every((hole, i) => canFillHole(hole[1], values[i]))) {
      holes.forEach((hole, i) => checkHole(element, hole, values[i]));
    }
    return element;
  };
}
