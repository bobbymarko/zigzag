# Contributing to ZigZag

Thanks for helping improve ZigZag! A photo of a design you stitched, a bug
report, a clearer explanation in the docs, and a code change are all welcome.

**You can open a focused pull request right away.** There's no need to open
an issue or get approval first. If you'd like feedback on an idea before you
start, [open an issue](https://github.com/simpsoka/zigzag/issues/new) and tell
us what you're trying to make.

## What we're building

ZigZag aims to make machine embroidery easy for anyone to get into. You
should be able to stitch your first design without spending a fortune on
software or wrestling with a clunky, outdated editor.

Keep the interface simple and clean. Before adding a button or setting,
ask what someone making their first design would need to know to use it.
Could a better default, a clearer label, or a small change to an existing
tool solve the problem? If a new control helps, explain when someone would
reach for it.

## Report a bug

In ZigZag, choose **Help → Report an Issue…** to start a GitHub issue with
your ZigZag version and operating system filled in. You can also
[file a report on GitHub](https://github.com/simpsoka/zigzag/issues/new)
and include those details yourself.

Tell us what you did, what you expected, and what happened instead. If the
problem depends on a particular design, a small file that reproduces it is
especially helpful. Only share files and images you have permission to post
publicly. A simplified design that shows the same problem works well.

## Show us how it stitched

If something looks different on fabric than it did on screen, a close-up
photo alongside a screenshot of the preview can help us see where the two
diverge. Share them in a [GitHub issue](https://github.com/simpsoka/zigzag/issues)
and point out the area to look at.

Include what you know about the machine, file format, fabric, stabilizer,
and design size. For example, “The gap between the red fill and black outline
only appears on the left edge when I stitch this at 50 mm wide” gives us
something specific to try.

## Work on the docs or code

For a documentation fix, you can edit the Markdown file directly on GitHub
and open a pull request. If an instruction confused you, telling us where
you got stuck is helpful too.

For code changes, start with Rust 1.95 or newer. See the development guide for
[build dependencies](docs/development.md#build) and a [map of the source code](docs/development.md#where-things-are).
From the repository root, choose the commands that fit your change.

```sh
cargo test                                       # Core tests, skips the editor
cargo test --features gui                        # Includes editor tests
cargo run --profile trial --features gui --bin zigzag-studio
```

To try Bluetooth upload to a Brother Skitch, use `--features gui,ble` in
the last command.

GitHub runs the second one on Linux, Windows and macOS for every pull
request. (A first contribution's run waits for one of us to start it.)

### Optional pre-commit checks

If you use [pre-commit](https://pre-commit.com/), run `pre-commit install` to
check staged files and run the workspace tests on Rust or TOML changes.
To try the checks without installing a Git hook, run `pre-commit run`.
To run the full test suite including the editor and translation checks, run
`pre-commit run cargo-test-gui --hook-stage manual --all-files`.
Workspace formatting and strict lint checks can report issues outside your
change. Run them separately with `pre-commit run cargo-fmt --hook-stage manual --all-files`
or `pre-commit run cargo-clippy --hook-stage manual --all-files`.

## Using AI

AI-assisted contributions are welcome. You're responsible for what you
submit. Read the whole diff, remove unrelated changes, and check that the
result works. If you used AI to write instructions, try them yourself.
If you used it to fix a bug, reproduce the problem and verify the fix.
Be ready to explain the change in your own words and say what you couldn't
test.

## Open a pull request

Keep the change focused on one problem. Describe what changed, why it helps,
and how you checked it. Link a related issue if there is one.

- **For changes that affect how a design stitches out**, include a test or
  a before-and-after example using the same design and settings. Photos of
  an actual sew-out are welcome and always optional.
- **For visible changes to the editor**, a screenshot or short recording
  helps reviewers see the difference.
- **For machine or file format changes**, mention which machines or
  software you tried and what you were able to verify.
