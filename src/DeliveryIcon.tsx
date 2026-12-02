const paths = {
  plus: "M12 5v14M5 12h14",
  compose: "M14 5H5v14h14v-9M10 14l1-4 8-8 3 3-8 8-4 1Z",
  team: "M3 4h12v9H9l-3 3v-3H3ZM17 8h4v11h-3v3l-4-3h-4v-3",
  chat: "M4 4h16v13H9l-5 4V4Zm4 5h8m-8 4h5",
  bolt: "M13 2 5 14h6l-1 8 9-13h-7l1-7Z",
  table: "M3 5h18v14H3Zm0 5h18M9 5v14",
  swimlane: "M3 5h18v14H3Zm0 7h18M8 5v14m6-14v7",
  terminal: "m5 7 4 5-4 5m7 0h7",
  list: "M9 6h11M9 12h11M9 18h11M4 6h1m-1 6h1m-1 6h1",
  search: "M10.5 17a6.5 6.5 0 1 1 0-13 6.5 6.5 0 0 1 0 13Zm5-2 4.5 4.5",
  schedule: "M12 7v5l3 2m5-2a8 8 0 1 1-16 0 8 8 0 0 1 16 0Z",
  local: "M7 3.5h10v2h3v15H4v-15h3Zm0 0v4h10v-4M8 12h8m-8 4h6",
  sliders: "M5 5v14m7-14v14m7-14v14M3 9h4m3 6h4m3-7h4",
  inbox: "M3 13 6 5h12l3 8v6H3Zm0 0h5l1 3h6l1-3h5",
  folder: "M3 6h7l2 2h9v11H3Z",
  next: "m7 10 5 5 5-5",
  previous: "m7 14 5-5 5 5",
  close: "m6 6 12 12M6 18 18 6",
  right: "m10 7 5 5-5 5",
  board: "M4 5h6v14H4Zm10 0h6v10h-6Z",
  filter: "M4 6h16M7 12h10m-7 6h4",
  sync: "M19 11a7 7 0 0 0-12-4L4 10m0-5v5h5m-4 3a7 7 0 0 0 12 4l3-3m0 5v-5h-5",
  check: "m6 12 4 4 8-8",
  alert: "M12 7v6m0 4h.01",
  panel: "M4 5h16v14H4zm6 0v14",
  more: "M5 12h.01M12 12h.01M19 12h.01",
  agent: "M8 4h8v3H8Zm-4 4h16v12H4Zm4 5h.01M16 13h.01M9 17h6M12 2v2",
  expand: "M14 4h6v6M20 4l-7 7M10 20H4v-6m0 6 7-7",
};

export default function DeliveryIcon({ name }: { name: keyof typeof paths }) {
  return (
    <svg
      className="delivery-icon"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.65"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={paths[name]} />
    </svg>
  );
}
