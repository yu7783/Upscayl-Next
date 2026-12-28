# Design

The design system of this app is what the page already uses. New parts follow it.

- Colours, radii and component sizes: daisyUI themes (`base-*`, `primary`, `rounded-btn`, `rounded-box`, `btn-xs` and so on). No fixed colours.
- Spacing and type: Tailwind's scale (`gap-2`, `p-2.5`, `text-xs`, `text-sm`). No arbitrary values for new spacing or type.
- Sidebar: one column of steps; extra information is `text-xs text-base-content/70`.
- Controls: real buttons, labels, radios and checkboxes; changes of state are announced with `role="status"`.
- Texts: `renderer/locales`, every language, simple words.
- Check in the built app at 600, 768 and 1440 px wide.
