// @enableElementTemplates
function List({ items, selected }) {
  return (
    <ul>
      {items.map((item) => (
        <li key={item.id} className={item.id === selected ? "selected" : "row"}>
          <span>{item.name}</span>
        </li>
      ))}
    </ul>
  );
}

const items = [
  { id: 1, name: "One" },
  { id: 2, name: "Two" },
  { id: 3, name: 3 },
];

export const FIXTURE_ENTRYPOINT = {
  fn: List,
  params: [{ items, selected: 1 }],
  sequentialRenders: [
    { items, selected: 1 },
    { items, selected: 2 },
    { items: [items[2], items[0]], selected: 2 },
    { items: [], selected: 2 },
  ],
};
