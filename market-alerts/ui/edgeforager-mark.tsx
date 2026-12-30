export function EdgeForagerMark({ mono = false }: { mono?: boolean }) {
  return (
    <svg width="40" height="40" viewBox="0 0 96 96" fill="none" aria-hidden="true">
      <g stroke={mono ? "currentColor" : "#8795D8"} strokeWidth="4.5">
        <path
          fill={mono ? "none" : "#2A265F"}
          d="M14 23 5 37Q4 39 5 42L20 88Q21 92 26 91L80 75Q83 74 84 72L90 59"
        />
        <path d="M31 78 22.5 90" />
      </g>
      <path
        fill={mono ? "none" : "#25204D"}
        stroke={mono ? "currentColor" : "#98F5DB"}
        strokeWidth="5"
        d="M17 20 68 4.5Q73 3 74.5 8L90.5 57Q92 62 87 63.5L36 79.5Q31 81 29.5 76L13.5 26.5Q12 21.5 17 20Z"
      />
      <path
        fill={mono ? "currentColor" : "#FBF8FF"}
        fillRule="evenodd"
        d="M31 58C29 52 26 43 29 36C32 29 39 26 45 26Q49 26 47 21C51 21 54 25 52 28C67 35 62 56 46 56C40 56 40 62 49 61C43 69 32 65 31 58Z
           M39 40a3.3 3.3 0 0 1 6.6 0v4.5a3.3 3.3 0 0 1-6.6 0Z
           M50 38a3.1 3.1 0 0 1 6.2 0v4.5a3.1 3.1 0 0 1-6.2 0Z"
      />
      <path
        fill={mono ? "currentColor" : "#FFD078"}
        d="M72 30Q73.5 37.5 80 39Q73.5 40.5 72 48Q70.5 40.5 64 39Q70.5 37.5 72 30Z"
      />
    </svg>
  );
}
