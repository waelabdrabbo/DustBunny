// Usage: node scripts/gpui-icons.mjs GearSix:duotone Minus:bold …
import { writeFileSync } from "node:fs";

for (const spec of process.argv.slice(2)) {
  const [name, weight] = spec.split(":");
  const { default: weights } = await import(
    `../node_modules/@phosphor-icons/react/dist/defs/${name}.es.js`
  );
  const paths = [weights.get(weight).props.children]
    .flat()
    .map(({ props: { d, opacity } }) =>
      opacity ? `<path d="${d}" opacity="${opacity}"/>` : `<path d="${d}"/>`,
    );
  const file = `${name.replace(/(?<=[a-z])[A-Z]|(?<=[A-Z])[A-Z](?=[a-z])/g, "-$&").toLowerCase()}-${weight}`;
  writeFileSync(
    new URL(
      `../crates/dustbunny-gpui/assets/icons/${file}.svg`,
      import.meta.url,
    ),
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">${paths.join("")}</svg>\n`,
  );
}
