/**
 * `createTemplate` for a React version that doesn't have it. It creates the normal
 * element, and checks that every hole leads to its value. React fills the holes without
 * looking at the element, so a wrong hole would otherwise not be noticed here.
 */

import type { ReactElement } from "react";

type Hole = [path: number[], kind: 0 | 1 | 2 | 3 | 4, type: string, name: string | number];
type Element = ReactElement<Record<string, unknown>>;

const TEXT_CONTENT = 0;
const TEXT_NODE = 1;
const HANDLER = 3;
const SLOT = 4;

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

function hasNode(child: unknown): boolean {
  return child != null && typeof child !== "boolean" && child !== "";
}

/** The children that have a DOM node. What's in a slot counts as one. */
function childNodes(element: Element): unknown[] {
  const children = element.props["children"];
  return (Array.isArray(children) ? children : [children]).filter(hasNode);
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
    const count = path[i + 1]!;
    const position = path[i]!;
    // There's a slot on this level if the count is 0.
    if (count !== 0 && nodes.length !== count) fail(`there are ${nodes.length} nodes`);
    if (count !== 0 && position < 0) fail("only a level with a slot can count from the end");
    node = nodes.at(position);
  }
  if (kind === SLOT) {
    checkSlot(node as Element, type, name, value, fail);
    return;
  }
  const element = (kind === TEXT_NODE ? parent : node) as Element;
  if (element.type !== type) fail(`the element is ${String(element.type)}`);
  const found =
    kind === TEXT_NODE ? node : element.props[kind === TEXT_CONTENT ? "children" : name];
  if (!Object.is(found, value)) fail(`it has ${String(found)} and not ${String(value)}`);
}

function checkSlot(
  parent: Element,
  type: string,
  position: string | number,
  value: unknown,
  fail: (reason: string) => void,
): void {
  if (parent.type !== type) fail(`the parent is ${String(parent.type)}`);
  const all = parent.props["children"];
  const children = Array.isArray(all) && !Object.is(all, value) ? all : [all];
  // The same value can also be somewhere else, such as a `null` that's always there.
  const positions = children.flatMap((child, i) =>
    Object.is(child, value) ? [children.slice(0, i).filter(hasNode).length] : [],
  );
  if (!positions.includes(position as number)) {
    fail(`the value is after ${positions.join(" or ") || "no"} nodes`);
  }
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
