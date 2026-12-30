# Worktrees

When two agents work in the same repository, they get in each other's way. A git worktree gives each its own copy of the files, on its own branch.

## Start an agent in one

```sh
afk new claude invoices --worktree
```

The worktree is made beside the repository, in `webshop-wt/invoices` for a repository called `webshop`, on a branch named `invoices`.

## See them all

```sh
afk wt
```

![The worktrees in the browser. One has a file that isn't committed; the other holds nothing of its own.](wt)

You see whose each worktree is and what's in it that is nowhere else: files that aren't committed, commits that aren't anywhere else, and files that git ignores, such as a `.env` that differs from the one in the repository. Ignored folders, such as `node_modules`, don't count. Worktrees that agents made themselves are on the list too. `--size` adds how much disk they take.

afk doesn't run a repository's own hooks or filters when it looks at it. When it makes a worktree for you, git runs them as usual.

## Remove them

```sh
afk wt rm invoices
```

afk only removes a worktree that holds nothing of its own. If there's work in it that would be lost, it stays, and afk tells you what it is.

Removing a session leaves its worktree alone, unless you ask for both:

```sh
afk rm invoices --worktrees
```

The same rule applies here: a worktree with something of its own stays.
