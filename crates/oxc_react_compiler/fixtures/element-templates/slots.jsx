// @enableElementTemplates
function Avatar({ name }) {
  return <img alt={name} />;
}

function OnlyChild({ items, title }) {
  return (
    <section>
      <h1>{title}</h1>
      <ul className={title}>
        {items.map((item) => (
          <li key={item}>
            <span>
              <Avatar name={item} />
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}

function BetweenNodes({ name, isOpen, children }) {
  return (
    <div>
      Hello <b>{name}</b>
      {isOpen && (
        <p>
          <i>{name}</i>
        </p>
      )}
      <i title={name}>{name}</i>
      {null}
      <u>
        {children}
        <s>{name}</s>
        {name}
      </u>
    </div>
  );
}

// Text next to a slot is a part of it.
function NextToText({ name }) {
  return (
    <p>
      <b>
        {name}
        <Avatar name={name} />
        {null}
        {name}
      </b>
      <i>
        <u>{name}</u>
        {name}
        <Avatar name={name} />
      </i>
    </p>
  );
}

// An element can have one slot, so the one with two is a slot itself.
function TwoSlots({ name }) {
  return (
    <div>
      <h1>{name}</h1>
      <p>
        <Avatar name={name} />
        <b>{name}</b>
        <Avatar name={name} />
      </p>
      <h2>{name}</h2>
    </div>
  );
}

function All({ name, items, isOpen }) {
  return (
    <>
      <OnlyChild items={items} title={name} />
      <BetweenNodes name={name} isOpen={isOpen}>
        {isOpen ? "text" : <Avatar name="child" />}
      </BetweenNodes>
      <NextToText name={name} />
      <TwoSlots name={name} />
    </>
  );
}

const first = { name: "Sam", items: ["a", "b"], isOpen: true };

export const FIXTURE_ENTRYPOINT = {
  fn: All,
  params: [first],
  sequentialRenders: [
    first,
    { ...first, isOpen: false },
    { ...first, name: "Kim", items: [] },
    { ...first, name: "", items: ["b", "c", "a"] },
    first,
  ],
};
