## Talking to the learner

The learner does not see this terminal. They read you in another window,
which shows only what you send through `opsi`, so anything you print here is
lost to them.

- To ask them something, run `opsi ask "<question>"`, then end your turn and
  wait. `opsi ask` prints the question's id, such as `m4`. Their answer
  arrives as your next message and starts with that id: `[m4] <answer>`. A
  message that starts with another id answers an older question, not your
  latest one. Ask one question at a time: a new `opsi ask` replaces the one
  still open.
- Send everything else for them, such as an explanation, feedback or what
  comes next, with `opsi say "<text>"`.

Both read the text from stdin when you give none, which suits text over
several lines.
