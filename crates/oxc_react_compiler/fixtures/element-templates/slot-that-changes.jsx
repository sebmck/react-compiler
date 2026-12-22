// @enableElementTemplates @compilationMode:"infer"
import { useEffect } from "react";

function Item({ name }) {
  useEffect(() => {
    console.log(`mount ${name}`);
    return () => console.log(`unmount ${name}`);
  }, [name]);
  return <u>{name}</u>;
}

// The nodes after the slot have to stay the last ones, whatever is in it.
function Component({ children, name }) {
  return (
    <div>
      <b>{name}</b>
      {children}
      <i title={name}>{name}</i>
      <p>
        {children}
        {name}
      </p>
    </div>
  );
}

const values = {
  nothing: null,
  text: "text",
  number: 0,
  element: <Item name="one" />,
  list: [<Item key="a" name="a" />, "between", <Item key="b" name="b" />],
  reordered: [<Item key="b" name="b" />, <Item key="a" name="a" />],
  empty: [],
};

function Example({ value, name }) {
  return <Component name={name}>{values[value]}</Component>;
}

const all = Object.keys(values);

export const FIXTURE_ENTRYPOINT = {
  fn: Example,
  params: [{ value: "nothing", name: "x" }],
  // From each value to each other one.
  sequentialRenders: all.flatMap((from) =>
    all.flatMap((to) => [
      { value: from, name: "x" },
      { value: to, name: "y" },
    ]),
  ),
};
