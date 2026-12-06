# Moving one field out of a struct

Struct update syntax (`..user`) moves every field not named into the new value,
so nothing needs to be cloned:

```rust
struct Book {
    title: String,
    author: String,
}

fn retitle(book: Book, title: String) -> Book {
    Book { title, ..book }
}
```
