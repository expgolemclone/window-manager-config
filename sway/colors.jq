def frame($state; $color; $text):
  "client.\($state) \($color) \($color) \($text) \($color) \($color)";
.dark | [
  frame("focused"; .primary; .on_primary),
  frame("unfocused"; .outline_variant; .on_surface),
  frame("focused_inactive"; .outline_variant; .on_surface)
] | join("; ")
