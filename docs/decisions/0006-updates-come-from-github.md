# 6. Updates come from GitHub

Status: chosen. [13](0013-releases-can-be-signed.md) adds a signature to this.

## What for

Copies of different ages cannot always talk to each other, so changing to a new version has to be easy. Whoever decides
what the new version is can run anything on everyone's PC.

## Chosen

When it opens, and every four hours, Earlybird asks GitHub for the newest release of this repository. If there is one, a
pop-up says what changed. Nothing is downloaded until someone clicks **Update now**. The program then comes over HTTPS, is
checked against the SHA-256 that GitHub gives for it, takes the place of the old one and starts.

Only published releases count. A draft is offered to nobody.

## Considered

- **Signing each release with a key kept off GitHub.** Safer, as a stolen account would not be enough. Someone has to keep
  that key safe and never lose it, since every copy trusts only that one. Worth doing if more than friends use this.
- **Friends passing new versions on to each other.** It needs no GitHub, but without such a key any friend could pass on a
  program of their own.

## Costs

- Whoever controls the GitHub account controls the updates. The checksum shows that a download arrived whole, not who made
  it. Two-factor sign-in on that account matters.
- GitHub sees the address of everyone who looks for updates. It can be turned off in the settings, under Updates.
- 0.1.0 cannot update itself: people on it download the next version by hand once.
