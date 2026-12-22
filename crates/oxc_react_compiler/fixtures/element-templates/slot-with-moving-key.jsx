// @enableElementTemplates @compilationMode:"infer"
import { useEffect } from "react";

function Item({ name }) {
  useEffect(() => {
    console.log(`mount ${name}`);
    return () => console.log(`unmount ${name}`);
  }, [name]);
  return <u>{name}</u>;
}

// `first` can be an element that moves behind the static one, and keeps its state. So the
// values there can't have a fragment around them.
function Moves({ first, isOpen, last, name }) {
  return (
    <section>
      <p>
        {first}
        <b>static</b>
        {isOpen ? <i>open</i> : last}
        {name}
      </p>
    </section>
  );
}

// A number has no key, so nothing can move there.
function Stays({ count, isOpen, last, name }) {
  return (
    <p>
      {count * 2}
      <b>static</b>
      {isOpen ? <i>open</i> : last}
      {name}
    </p>
  );
}

function Example({ isFirst }) {
  const item = <Item key="item" name="item" />;
  return (
    <>
      <Moves
        first={isFirst ? item : "start"}
        isOpen={false}
        last={isFirst ? "end" : item}
        name="n"
      />
      <Stays count={isFirst ? 1 : 2} isOpen={isFirst} last="end" name="n" />
    </>
  );
}

export const FIXTURE_ENTRYPOINT = {
  fn: Example,
  params: [{ isFirst: true }],
  sequentialRenders: [{ isFirst: true }, { isFirst: false }, { isFirst: true }],
};
