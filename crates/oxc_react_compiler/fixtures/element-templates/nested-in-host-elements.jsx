// @enableElementTemplates
function Avatar({ name }) {
  return <img alt={name} />;
}

function Card({ name, note, items, isOpen }) {
  return (
    <section>
      <header title={name}>
        <h1>{name}</h1>
        <small>static</small>
      </header>
      <Avatar name={name} />
      <>
        {isOpen && (
          <p>
            <b>{note}</b>
          </p>
        )}
        {isOpen ? (
          <p>
            <i>open</i>
          </p>
        ) : (
          <p>
            <u>closed</u>
          </p>
        )}
      </>
      <ul>
        {items.map((item) => (
          <li key={item}>
            <Avatar name={item} />
            <span>
              <b>{item}</b>
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}

const first = { name: "Sam", note: "Hi", items: ["a", "b"], isOpen: true };

export const FIXTURE_ENTRYPOINT = {
  fn: Card,
  params: [first],
  sequentialRenders: [
    first,
    { ...first, isOpen: false },
    { ...first, name: "Kim", items: ["b", "c"] },
    first,
  ],
};
