export default function Artwork() {
  return (
    <svg className="art" viewBox="0 0 244 150" fill="none" aria-hidden>
      <defs>
        <linearGradient id="panel" x1="0" y1="0" x2=".8" y2="1">
          <stop stopColor="#F4F9FF" />
          <stop offset="1" stopColor="#DDEAFF" />
        </linearGradient>
        <linearGradient id="shell" x2=".9" y2="1">
          <stop stopColor="#fff" />
          <stop offset="1" stopColor="#F6FAFF" />
        </linearGradient>
      </defs>
      <ellipse cx="122" cy="133" rx="98" ry="5" fill="#2563EB" opacity=".095" />
      <path
        d="M15 101c-10-29 19-60 50-65C105 30 116 2 157 10s38 35 59 54 15 51-11 60H40c-12-2-20-11-25-23"
        fill="#4D8BF6"
        opacity=".075"
      />
      <g strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
        <path
          d="M83 58V38a11 11 0 0 1 11-11h69a11 11 0 0 1 11 11v43"
          stroke="#6098FA"
          strokeDasharray="3 6"
        />
        <rect
          x="108"
          y="12"
          width="32"
          height="30"
          rx="10"
          fill="#2866E1"
          stroke="#2866E1"
        />
        <path d="M116.5 23.5h14l-3.5-3.5m4.5 10.5h-14l3.5 3.5" stroke="white" />
        <path
          d="M71 112l-3 15-11 4h49l-11-4-3-15"
          fill="#D3E4FF"
          stroke="#84A8E8"
        />
        <rect
          x="22"
          y="49"
          width="118"
          height="71"
          rx="7"
          fill="url(#shell)"
          stroke="#7399DB"
        />
        <rect
          x="22"
          y="49"
          width="118"
          height="62"
          rx="7"
          fill="url(#panel)"
          stroke="#7399DB"
        />
        <path
          d="M23 104l30-32a6 6 0 0 1 9 0l28 32"
          fill="#C1D9FF"
          stroke="none"
        />
        <path
          d="M55 106L90 70a6 6 0 0 1 9 0l38 36"
          fill="#A3C5FC"
          stroke="none"
        />
        <circle cx="71" cy="66" r="5" fill="#fff" />
        <path d="M79 115.5h5" stroke="#8FB1EE" />
        <rect
          x="128"
          y="73"
          width="86"
          height="55"
          rx="6"
          fill="url(#shell)"
          stroke="#4777CC"
        />
        <rect x="133" y="78" width="76" height="45" rx="2" fill="#D7E7FF" />
        <path d="M133 105l21-15 15 14 14-13 26 25v7h-76z" fill="#B5D1FC" />
        <path d="M140 123l31-32a5 5 0 0 1 7 0l31 32z" fill="#7DADFA" />
        <path
          d="M120 126h102c0 4-3 7-7 7h-88c-4 0-7-3-7-7z"
          fill="#F6FAFF"
          stroke="#4777CC"
        />
        <path d="M163 127h16" stroke="#4777CC" />
        <path
          d="M32 28v9m-4.5-4.5h9M208 37v11m-5.5-5.5h11M105 83v8m-4-4h8"
          stroke="#72A6FF"
        />
      </g>
      <circle cx="227" cy="67" r="2.4" fill="#85AEF8" />
      <circle cx="10" cy="64" r="2" fill="#85AEF8" />
    </svg>
  );
}
