// @enableElementTemplates
import { Children } from "react";

// Reads the props of the elements it gets, so they can't be templates.
function Tabs({ header, children }) {
  return (
    <div>
      {header.props.title}
      {Children.map(children, (child) => child.props.title)}
    </div>
  );
}

function Component({ name }) {
  return (
    <div>
      <Tabs
        header={
          <p title={name}>
            <b>header</b>
          </p>
        }
      >
        <p title="first">
          <b>{name}</b>
        </p>
        <p title="second">
          <b>{name}</b>
        </p>
      </Tabs>
    </div>
  );
}

export const FIXTURE_ENTRYPOINT = {
  fn: Component,
  params: [{ name: "a" }],
  sequentialRenders: [{ name: "a" }, { name: "b" }],
};
