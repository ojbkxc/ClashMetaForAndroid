## Contributing to Clash for Android

#### Code Style

Please use `Android Studio` or `Intellij IDEA` to open the project and use the project code style profile.

`File` -> `Settings` -> `Editor` -> `Code Style` -> `C/C++ and Kotlin` -> `Scheme` -> `Project`



#### Pinned native patches

Initialize the pinned submodules and run `python3 tools/apply_mihomo_diagnostics.py`
before native Go tests. Android Gradle builds invoke the same helper automatically
(Python 3 and Git are required; set `PYTHON` to the Python executable if needed).
The diagnostics patch only instruments existing URL tests and must not change
probes or routes. The separate mobile health hook lets eligible static groups
share one batch. The queue patch protects concurrent history reads and writes.
A changed upstream hunk fails the build. Review patches before updating the core.
To restore the pristine submodule, run the helper with `--revert`.
Never commit its generated source changes into the upstream submodule.

#### License

Contributing to Clash for Android that assumes you allow code to be merged into closed-source branch of Clash for Android. Other terms follow the [GPLv3](https://www.gnu.org/licenses/gpl-3.0.html)

