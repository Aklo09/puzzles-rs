# Rust Doc Comments

A doc comment is the contract of an item: what it does, what it needs, what it gives back and how it fails. Its reader sees the rendered page, not the source, and cannot ask you what you meant.

This file is part of the `rust-conventions` skill and is complete for `///` and `//!` comments. The `doc-writing` skill is for markdown documents; do not apply it here.

## Before Writing: Read the Code
Every sentence is a claim that a caller will rely on, so take it from the code and not from the item's name.
1. Read the body, and the bodies of the functions it returns errors from.
2. List every way it can fail: each `Err` and `?`, and each `panic!`, `assert!`, `unwrap`, `expect`, index, slice, division and overflow that an argument can trigger.
3. Try the edges: zero, empty, negative, maximum, `None`. Read the tests, or run the case in a doctest.
4. If the behavior looks wrong, report it. Do not document a bug as intended, and do not fix it as part of a documentation task.

## Layout
Use this order, and leave out what does not apply:

1. Summary: one sentence, then a blank line.
2. Details: the rest of the contract, in prose.
3. `# Safety`, `# Errors`, `# Panics`, in that order.
4. `# Examples`, always last and always plural.

A topic that callers need to find again gets its own heading before these sections, such as `# Precision`, `# Platform-specific behavior` or `# Parsing and printing`.

## Summary Line
Rustdoc shows the first paragraph alone in module indexes and search results. It must make sense there, next to nothing but the item's name.

- Write one sentence of about 10 to 15 words that ends with a period. Move a second sentence to the details.
- **Functions and methods** start with a third-person verb: "Returns", "Creates", "Converts", "Parses". Not "Return", "This function returns" or "The magnitude."
- **Functions returning `bool`** start with "Returns `true` if". Say what `false` means when it is not simply the opposite.
- **Types, modules, constants and fields** are noun phrases: "An instant in time, as nanoseconds since the Unix epoch."
- **Enum variants** say what the variant means or when it occurs. For an error variant, that is the condition that causes it.
- Add something the name does not say. A formula or symbol alone is not a summary: write "Returns the square root of `x`.", not "`√x`."

## Details
Say what the signature cannot:
- units, valid ranges, rounding, and what happens at the edges;
- the meaning of `None`, and of each part of a returned tuple;
- side effects, and what state is left behind after an error;
- which similar item to use instead, and when: "This does not preserve order. If you need the order, use [`remove`]."
- cost, when a caller would choose differently because of it.

Describe parameters in these sentences, with their names in backticks. Do not add an `# Arguments` section and do not repeat types.

Be specific: give the exact value, unit, limit or variant. "Fails for large values" does not help; "Returns `None` from `10^10` up" does.

Leave out what is not part of the contract:
- **How the body works.** If the body could be rewritten without changing behavior, the docs should survive the rewrite.
- **Who calls it.** "Used by the parser" goes out of date and does not help a caller.
- **What the reader cannot open,** such as private items, or design notes and test files in the repository.
- **History and evidence,** such as dates, measurements and earlier behavior.
- **Padding,** such as hedges, "Note that", and praise words like "powerful", "simply" or "easily".

When a fact you leave out matters to a maintainer, put it in a `//` comment beside the code.

## Sections
- **`# Errors`** is for every public function that returns `Result`. Name each variant and its condition: "Returns [`Error::Negative`] if `x` is negative." If it cannot fail, say so and say why it returns a `Result`.
- **`# Panics`** is for every panic a caller can trigger, with the condition. Do not mention panics that only a bug inside the crate could cause.
- **`# Safety`** is for every `unsafe fn` and `unsafe trait`. State what the caller or implementer must guarantee.

## Examples
Give an example to the crate root, each public module meant for direct use, each public type, trait and macro, and each public function. Skip it only when one line of prose already settles every question, as for a plain getter or a constant.

- **Show why or when, not only how.** Pick inputs that reveal something: the rounding, the boundary, the case that fails. `add(2, 2)` teaches nothing.
- **Prove results with `assert_eq!`,** not `println!`, so that the test checks the documentation.
- **Make it complete.** Show the `use` lines, starting from the public path a user would write.
- **Use `?`, not `unwrap()`.** End with a hidden line that names the error type: `# Ok::<(), Box<dyn std::error::Error>>(())`. Compare an `Option` directly: `assert_eq!(x.next(), Some(3))`.
- **One point per block.** Introduce each block after the first with a sentence that says what it shows.
- **Hide only noise** with a leading `# `. If readers need the line to use the item, show it.

Mark a block by what it is:

| Fence | Use for |
|-------|---------|
| no tag | Rust that compiles and runs. This is the default. |
| `should_panic` | Showing a panic. |
| `no_run` | Code that must compile but not run, such as network or file access. |
| `compile_fail` | Showing that a misuse is rejected by the compiler. |
| `text` | Anything that is not Rust: output, file formats, diagrams. |
| `ignore` | Avoid: nothing checks it. Give the reason if you must: `ignore (needs hardware)`. |

Two traps:
- An untagged block is compiled as Rust, and so is text indented by four spaces.
- Doctests link to the library as an outside user. They cannot reach private items, and Cargo does not run them for binary crates. Use a unit test there.

## Links
- Link an item where the reader may want to go next, usually at its first mention: ``[`Parser`]``, ``[`Parser::new`]``, ``[`Self::len`]``.
- If the item is not in scope, give its path instead of adding a `use` for the docs: ``[`Parser`](crate::Parser)``. Leave the path out when the link already resolves, or rustdoc warns.
- A public item's docs cannot link to a private item. Describe the behavior instead.
- When two items share a name, write `struct@Name`, `fn@name` or `name()`.
- Put types with generics in backticks. A bare `Vec<T>` is read as an HTML tag.

## Types, Modules and the Crate Root
- **A type's page** explains the concept, its invariants and how to get a value, and links the main methods. Put what is true of the whole type here and not on every method: range, rounding, equality, default value, text format.
- **A trait implementation** needs docs only where it does more than the trait promises, such as the syntax that `FromStr` accepts.
- **A public module** says what it holds, when to use it and which item to start with. A private module needs a line or two for maintainers.
- **The crate root** is the front page. In order: what the crate is for in one sentence, a short realistic example, the main types and how they fit together, what is not supported, longer topics under their own headings, and the Cargo features.

Private items follow the same summary rules, but get only what a maintainer needs, without examples.

## A Worked Example
Weak: it repeats the signature, describes the loop, and leaves the one surprising case out.

```rust,ignore
/// Truncates the text.
///
/// This function takes a string and a maximum length and returns a string
/// slice. It steps backwards until it finds a character boundary.
pub fn truncate(text: &str, max_bytes: usize) -> &str
```

Better:

```rust
/// Returns the longest prefix of `text` that fits in `max_bytes` bytes.
///
/// The cut always falls between two characters, so the result is shorter than
/// `max_bytes` when a multi-byte character crosses the limit. To limit the
/// number of characters instead, use [`str::chars`] with [`Iterator::take`].
///
/// # Examples
///
/// ```
/// use my_crate::truncate;
///
/// assert_eq!(truncate("hello", 3), "hel");
/// // `é` takes two bytes, and only one of them fits.
/// assert_eq!(truncate("né", 2), "n");
/// ```
pub fn truncate(text: &str, max_bytes: usize) -> &str {
    let mut end = max_bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}
```

With an error, and `?` in the example:

```rust
/// The reason a port number was rejected.
#[derive(Debug, PartialEq, thiserror::Error)]
pub enum PortError {
    /// The text is not a whole number from 0 to 65535.
    #[error("not a port number")]
    Invalid,
    /// The port is 0, which the system reserves.
    #[error("port 0 is reserved")]
    Reserved,
}

/// Parses a port number that a server can listen on.
///
/// Spaces are not trimmed, so `" 80"` is rejected.
///
/// # Errors
///
/// Returns [`PortError::Invalid`] if `text` is not a whole number from 0 to
/// 65535, and [`PortError::Reserved`] if it is 0.
///
/// # Examples
///
/// ```
/// use my_crate::{PortError, parse_port};
///
/// assert_eq!(parse_port("8080")?, 8080);
/// assert_eq!(parse_port("0"), Err(PortError::Reserved));
/// # Ok::<(), PortError>(())
/// ```
pub fn parse_port(text: &str) -> Result<u16, PortError> {
    match text.parse() {
        Ok(0) => Err(PortError::Reserved),
        Ok(port) => Ok(port),
        Err(_) => Err(PortError::Invalid),
    }
}
```

## Improving Existing Docs
1. Work from the outside in: crate root, modules, main types, then functions.
2. Keep what is already good. Rewrite a comment only when you can name the rule it breaks.
3. Do not lose facts. Move a fact that does not belong in the docs to a `//` comment; delete it only if it is wrong or the code already says it.
4. Change only comments, so that the diff is easy to review. Wrap lines at the width the file already uses, because `rustfmt` does not wrap comments.
5. List the summaries of a module one under another and read them as an index. Similar items should read alike, and each should tell you which one to open.

## Checking
Reread each comment as a caller who sees only the rendered page. Could they use the item correctly without opening the source? Is a term used before it is explained? Delete any sentence they would skip.

Run the verification command from the brief, or the default one in `SKILL.md`. While you work, these are faster:

```
cargo test --doc -p <crate> --all-features
cargo rustdoc -p <crate> --all-features -- -D warnings -W missing_docs
```

The second fails on broken links and lists public items without docs. Do not silence it with a comment that only repeats the name.

## Models to Imitate
When unsure how to phrase something, look at how these sources document a similar item.
- **std:** `$(rustc --print sysroot)/lib/rustlib/src/rust/library`, if the `rust-src` component is installed. See `Vec::swap_remove` and `Vec::drain` in `alloc/src/vec/mod.rs`, and `read_to_string` in `std/src/fs.rs`.
- **jiff:** `~/.cargo/registry/src/*/jiff-*/src` if a project on this machine uses it, or docs.rs. See the front page in `lib.rs`, and the `Timestamp` type and its `checked_add` in `timestamp.rs`.

Both differ from these rules in places: jiff titles its sections `# Example` and starts some summaries with "Return" or "Add". Follow these rules there.
