#!/bin/sh
# Publish wiki/ to a project wiki's git repository (GitHub, Gitea or
# GitLab), which is a mirror of wiki/: edit the pages here, never there.
#
#   sh scripts/publish-wiki.sh WIKI_REPO [--gitlab] [--push]
#
# WIKI_REPO is the wiki's clone URL (on GitHub and Gitea the project's URL
# with .wiki.git in place of .git) or a local clone. The pages are copied
# into a fresh clone, pages that are no longer in wiki/ are removed, and
# the result is committed there with the source commit in the message.
# --gitlab names the sidebar _sidebar.md (GitLab's name; it has no
# footer, so _Footer.md is left out). --push pushes the commit; without it
# the clone is left in place and its path printed, to look at first.
set -eu

repo=""
gitlab=0
push=0
for a in "$@"; do
    case "$a" in
        --gitlab) gitlab=1 ;;
        --push) push=1 ;;
        -*) echo "unknown option $a" >&2; exit 2 ;;
        *) repo="$a" ;;
    esac
done
if [ -z "$repo" ]; then
    echo "usage: sh scripts/publish-wiki.sh WIKI_REPO [--gitlab] [--push]" >&2
    exit 2
fi

root=$(cd "$(dirname "$0")/.." && pwd)
src="$root/wiki"
if [ -n "$(git -C "$root" status --porcelain -- wiki)" ]; then
    echo "wiki/ has uncommitted changes: commit them first" >&2
    exit 1
fi
rev=$(git -C "$root" rev-parse --short HEAD)

work=$(mktemp -d)
git clone --quiet "$repo" "$work/wiki"
dst="$work/wiki"

# The mirror holds exactly the pages of wiki/.
find "$dst" -maxdepth 1 -type f -name '*.md' -exec rm -f {} +
for f in "$src"/*.md; do
    name=$(basename "$f")
    case "$name" in
        _Sidebar.md) [ "$gitlab" = 1 ] && name=_sidebar.md ;;
        _Footer.md) [ "$gitlab" = 1 ] && continue ;;
    esac
    cp "$f" "$dst/$name"
done

git -C "$dst" add -A
if git -C "$dst" diff --cached --quiet; then
    echo "the wiki is already up to date with wiki/ at $rev"
    rm -rf "$work"
    exit 0
fi
git -C "$dst" commit --quiet -m "Wiki from wiki/ at $rev"
if [ "$push" = 1 ]; then
    git -C "$dst" push --quiet
    echo "published wiki/ at $rev"
    rm -rf "$work"
else
    echo "committed in $dst (not pushed): look, then run git -C \"$dst\" push"
fi
