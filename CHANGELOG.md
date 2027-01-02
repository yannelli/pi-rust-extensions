# Changelog

All notable changes to pi-rust-extensions are documented here. Versions follow [Semantic Versioning](https://semver.org/); before 1.0, breaking changes bump the minor version.

## [0.5.68] - 2027-01-01

### Fixed

- **script:** charge arrays once and fail on oversized host arguments ([a3ffe17](https://github.com/yannelli/pi-rust-extensions/commit/a3ffe17926cdd7d45b46971694f569aebea513d6))

## [0.5.67] - 2027-01-01

### Fixed

- **script:** track builtins in the run's heap session ([6159ad1](https://github.com/yannelli/pi-rust-extensions/commit/6159ad1a26971c15f0313b3701d54ad411d9e60b))

## [0.5.66] - 2027-01-01

### Fixed

- **daemon:** match npm 12's node environment ([0460526](https://github.com/yannelli/pi-rust-extensions/commit/0460526cc918377bd162a5e15c219721bcb18765))
- **daemon:** accept only exact npm shims ([fb3ef38](https://github.com/yannelli/pi-rust-extensions/commit/fb3ef38e5d81ae6c379f39ac42a885199f701581))
- **daemon:** start node behind npm's pi.cmd ([7b3caee](https://github.com/yannelli/pi-rust-extensions/commit/7b3caee1f62c7732531bf581354aa29c74dc9d6a))

## [0.5.65] - 2027-01-01

### Added

- **rewind:** ship compact checkpoints ([9f05e4e](https://github.com/yannelli/pi-rust-extensions/commit/9f05e4e5f084937d9ea05708539f309c2029abfa))

## [0.5.64] - 2026-12-31

### Changed

- **sdk:** narrow tokio features ([300f28b](https://github.com/yannelli/pi-rust-extensions/commit/300f28b397131bffd45c51fafa7264e64d0d62eb))

## [0.5.63] - 2026-12-31

### Fixed

- **subagents:** await workflow tool registration ([6bc2376](https://github.com/yannelli/pi-rust-extensions/commit/6bc23764eb65df6b828547ccc758ce990347c8df))

## [0.5.62] - 2026-12-31

### Added

- **rewind:** release snapshot engine ([0610b72](https://github.com/yannelli/pi-rust-extensions/commit/0610b72a4f936e91d928d0104cdd78fdb337c853))

## [0.5.61] - 2026-12-31

### Added

- **rewind:** move to its own repository ([d449ebd](https://github.com/yannelli/pi-rust-extensions/commit/d449ebd2513e210024781ab82ab05c458e4a2099))

### Fixed

- **rewind:** keep the extension path ([72e02a4](https://github.com/yannelli/pi-rust-extensions/commit/72e02a4cd7170519840980e3a44a0137ee0dfb56))

## [0.5.60] - 2026-12-30

### Fixed

- **marketplace:** check link hosts, ports and pins ([0de206e](https://github.com/yannelli/pi-rust-extensions/commit/0de206e7dc5666b3e0c158117af1763d6bac5859))

## [0.5.59] - 2026-12-30

### Added

- **marketplace:** list original packages of ports ([e2f5a02](https://github.com/yannelli/pi-rust-extensions/commit/e2f5a0233dc85e131331d4f9b1bbfb678e6ed11b))
- **marketplace:** list authors and websites ([e7089ff](https://github.com/yannelli/pi-rust-extensions/commit/e7089ff9d72b1374b61e2078be87de016c81e34f))

## [0.5.58] - 2026-12-30

### Fixed

- **release:** reject files missing from index.json ([3b0b61b](https://github.com/yannelli/pi-rust-extensions/commit/3b0b61bd17a7f6da77c34bf5e9f7cd5416b548a8))

## [0.5.57] - 2026-12-30

### Added

- complete extension command arguments ([40b813a](https://github.com/yannelli/pi-rust-extensions/commit/40b813a42e8052cdc558d4a2e3d83e4c731d5a2a))
- **subscription-router:** complete /router arguments ([48b5a55](https://github.com/yannelli/pi-rust-extensions/commit/48b5a55791bbc754de9e9804aefc58ed33b80a03))
- **sdk:** add word completions ([8985490](https://github.com/yannelli/pi-rust-extensions/commit/8985490bee5d3878200c7a397e609f6fd7cf1ccc))

### Fixed

- stop completing finished words ([2649489](https://github.com/yannelli/pi-rust-extensions/commit/26494895e04ecce2a79c6e997015777c89f67977))

## [0.5.56] - 2026-12-30

### Added

- **telnyx:** add external extension ([5e2988c](https://github.com/yannelli/pi-rust-extensions/commit/5e2988c60c43c6b65edf57b68627d328eb98b48d))

### Fixed

- **marketplace:** skip external entries in build script ([0a821ef](https://github.com/yannelli/pi-rust-extensions/commit/0a821efab81c1f69000dc6321c17da14ef0319c4))

## [0.5.55] - 2026-12-30

### Added

- **marketplace:** build external extensions ([a6b8fe7](https://github.com/yannelli/pi-rust-extensions/commit/a6b8fe78943ea88e5c0bec94891f7366ed930637))
- **marketplace:** index external extensions ([b5098c6](https://github.com/yannelli/pi-rust-extensions/commit/b5098c61aafad7edb449f7d86354615fa71c9a6b))

## [0.5.54] - 2026-12-30

### Added

- **sdk:** add startup header calls ([2fa10b0](https://github.com/yannelli/pi-rust-extensions/commit/2fa10b00850a4e3cb7aa5637e2b13cb15df2cee5))

## [0.5.53] - 2026-12-28

### Fixed

- **daemon:** bound .git file reads ([7781a9c](https://github.com/yannelli/pi-rust-extensions/commit/7781a9c722a6530d3bac4fb5765ede43c331f86b))

## [0.5.52] - 2026-12-27

### Fixed

- **daemon:** check files in pi arguments ([1a87772](https://github.com/yannelli/pi-rust-extensions/commit/1a87772e59b697e2f47e36118b7cfa04654f3fe3))
- **subagents:** share budgets with nested workflows ([309bf0f](https://github.com/yannelli/pi-rust-extensions/commit/309bf0fc8877efed3f2d886de20c1c1f84e3269f))
- **script:** bound writers and nested runs ([01aead5](https://github.com/yannelli/pi-rust-extensions/commit/01aead594940e29819fa437a92a73c3425e7dc86))
- **daemon:** check folder access before starting pi ([c54199d](https://github.com/yannelli/pi-rust-extensions/commit/c54199d34ea2ebbee6445a924a37e0d1cf04120c))
- **daemon:** bound each connection's write queue ([2d4548b](https://github.com/yannelli/pi-rust-extensions/commit/2d4548bfdf6bd460b8c6def6146d92ea13882daa))
- **daemon:** cap the hello line before buffering it ([edaefd1](https://github.com/yannelli/pi-rust-extensions/commit/edaefd11dc91b4a258fc52863856791a42336e55))
- **daemon:** check the endpoint owner before hello ([a08adf1](https://github.com/yannelli/pi-rust-extensions/commit/a08adf1f176390631bdd5ada6d2ecba77c85d4f9))
- **daemon:** skip extensionless programs on Windows ([7d66ce8](https://github.com/yannelli/pi-rust-extensions/commit/7d66ce876fe0b159d428800fdf2badc3518bb5cf))
- **daemon:** escape batch file arguments for cmd.exe ([63e1f51](https://github.com/yannelli/pi-rust-extensions/commit/63e1f517acb12e11bd88de6ac3b314920da3a5a6))

## [0.5.51] - 2026-12-27

### Added

- **turn-stats:** add settings panel (#130) ([e64512e](https://github.com/yannelli/pi-rust-extensions/commit/e64512e4d7fc63539d425d41dc0493324c1a8f33))

### Fixed

- **daemon:** keep agents on Node runtime ([33c882c](https://github.com/yannelli/pi-rust-extensions/commit/33c882c3080ebde2aa6a28d21e6eea2b1fd99cc4))
- **extensions:** omit guidance for tools the agent cannot call (#131) ([4d217be](https://github.com/yannelli/pi-rust-extensions/commit/4d217bec811e9c9ca92fb3ace8c93026a2613d96))
- **daemon:** start pi instead of Node ([5053db1](https://github.com/yannelli/pi-rust-extensions/commit/5053db124128be86b74e801bb25f4b0ae164cd84))

## [0.5.50] - 2026-12-27

### Added

- **turn-stats:** add per-turn stats (#129) ([ea2141f](https://github.com/yannelli/pi-rust-extensions/commit/ea2141f62a1802e1c985c8b0824b97860194a549))

## [0.5.49] - 2026-12-27

### Added

- **statusline:** Redesign statusline presets ([e0c9912](https://github.com/yannelli/pi-rust-extensions/commit/e0c9912472688daf773a70eed6066a27a12c34b4))
- **rtk:** Port RTK optimizer ([97738a9](https://github.com/yannelli/pi-rust-extensions/commit/97738a9a5c6ce08b44ef0d988bafe2e228c63db7))
- **statusline:** Expand statusline color schemes ([5fa700c](https://github.com/yannelli/pi-rust-extensions/commit/5fa700c9f38691c37ec9ee4f37cf8f81a21f5389))
- **zentui:** port ZenTUI to Rust ([b804aa7](https://github.com/yannelli/pi-rust-extensions/commit/b804aa74284dbccf266a70fcc509d48f43071299))
- **statusline:** Join badges and align rows ([4866c46](https://github.com/yannelli/pi-rust-extensions/commit/4866c46ad0c360a6a26f677b9b5a655b57b75047))
- **statusline:** Expand statusline customization ([ebfd2b9](https://github.com/yannelli/pi-rust-extensions/commit/ebfd2b9e0d2ea407e908759e544a23f6a0314118))

### Changed

- **statusline:** reduce footer allocations ([ee67bf8](https://github.com/yannelli/pi-rust-extensions/commit/ee67bf8a2ef75767a2f144d4a7eb0554b55c438b))
- **sdk:** share event payloads ([cc3bcfa](https://github.com/yannelli/pi-rust-extensions/commit/cc3bcfa4b8feea00d8afe797a084acb71ebd465f))

### Fixed

- **rtk:** preserve search output ([dd2b2e0](https://github.com/yannelli/pi-rust-extensions/commit/dd2b2e0ffc27724442f5f9760d0ff3f9eb212578))
- **zentui:** limit background refreshes ([fdc9727](https://github.com/yannelli/pi-rust-extensions/commit/fdc9727119cc47c597989a23975a340df2d70e74))
- **statusline:** preserve settings and labels ([802228f](https://github.com/yannelli/pi-rust-extensions/commit/802228fe1e1c2b1257998f8333c63987147b6903))
- **rtk:** Set RTK catalog version ([32c07fa](https://github.com/yannelli/pi-rust-extensions/commit/32c07faa96568c98da19fca24d9f1a2c25e4476e))
- **statusline:** Space context meter dots ([295d656](https://github.com/yannelli/pi-rust-extensions/commit/295d6567b8218de6f951f1a93f8cc4d855cbc9d7))
- **statusline:** Handle partial context updates ([85f42db](https://github.com/yannelli/pi-rust-extensions/commit/85f42dbe1b41452a189940ed4e0108b2ff181726))
- **statusline:** Preview badges and reset overrides ([ef2c37e](https://github.com/yannelli/pi-rust-extensions/commit/ef2c37ef6e985e3d0de1ee203e5b5eb2660a0f7b))
- **statusline:** Validate project preset resets ([5d8f6c9](https://github.com/yannelli/pi-rust-extensions/commit/5d8f6c993338728f0384c979df50de8c5d9ca6b5))

## [0.5.48] - 2026-12-27

### Added

- **daemon:** add live daemon handover ([62df120](https://github.com/yannelli/pi-rust-extensions/commit/62df1201d550da54a60ff151834baf1ec4df9c10))

## [0.5.47] - 2026-12-26

### Fixed

- **deferred:** keep undeclared tools out of wildcard rules ([74a0ad2](https://github.com/yannelli/pi-rust-extensions/commit/74a0ad29af4df93872f85b505d0b206bf7c216e6))

## [0.5.46] - 2026-12-26

### Fixed

- **deferred:** activate explicitly enabled tools ([0371dd3](https://github.com/yannelli/pi-rust-extensions/commit/0371dd3a75de78ca01e180e7724820033b840532))

## [0.5.45] - 2026-12-26

### Added

- **marketplace:** publish verified npm parity ([9250ea5](https://github.com/yannelli/pi-rust-extensions/commit/9250ea50fd742a19d6308c3b7403605c122a509d))
- **statusline:** Show live extension activity ([c856cc5](https://github.com/yannelli/pi-rust-extensions/commit/c856cc57db412042e0ede91c63fdd92828820bd2))
- **sdk:** Publish extension activity summaries ([ba2fbf5](https://github.com/yannelli/pi-rust-extensions/commit/ba2fbf53828e4cee92d29e484abfbbca5799514d))

### Fixed

- **daemon:** Group closed connections ([901dbdf](https://github.com/yannelli/pi-rust-extensions/commit/901dbdfdb9f9676ac04a68242c3252fbe86c6684))
- **daemon:** Improve agents screen layout ([5db37eb](https://github.com/yannelli/pi-rust-extensions/commit/5db37eb234439d08cdc74bc84301a79d2a3d7c17))
- **daemon:** Stabilize live agent navigation ([697417e](https://github.com/yannelli/pi-rust-extensions/commit/697417ea5852a1a59d35be220af7e7c7001454e0))
- **daemon:** Release closed panel connections ([98c0188](https://github.com/yannelli/pi-rust-extensions/commit/98c018889f7b8566848b9cd4b785c841ccfec944))
- **daemon:** Restore agents shell exit ([4eea3fd](https://github.com/yannelli/pi-rust-extensions/commit/4eea3fd252cd0cdddbe5b63754a88d6bec3732a5))
- **statusline:** Fit crowded preset badges ([770cd4a](https://github.com/yannelli/pi-rust-extensions/commit/770cd4a1199519c71ca5532e40f2ea892177cfd2))
- **statusline:** Preserve editor drafts and selection ([142b1bb](https://github.com/yannelli/pi-rust-extensions/commit/142b1bbc980b4266c84a48da19f2f7055d15f1bd))
- **statusline:** Preserve narrow activity counts ([b3b9ffc](https://github.com/yannelli/pi-rust-extensions/commit/b3b9ffc544379167a67b1970046c9626548cd302))
- **daemon:** keep every agent that just ended in the list ([aadbc5e](https://github.com/yannelli/pi-rust-extensions/commit/aadbc5e99784a27f187cd80499c801823818cdca))
- **daemon:** do not restart unnamed agents after a crash ([69debbe](https://github.com/yannelli/pi-rust-extensions/commit/69debbece592c2c297c50c7d7508a92cbf2fdd4e))
- **daemon:** do not retry a pi that ends at once ([5e1ac8f](https://github.com/yannelli/pi-rust-extensions/commit/5e1ac8f538fbb3ea120eea2aae77e82d2abd4f67))
- **daemon:** drop ended unnamed agents from the list first ([7506a4d](https://github.com/yannelli/pi-rust-extensions/commit/7506a4ded5ef92100bea8d3f78ba2713397ed4b3))
- **daemon:** restart a conversation whose pi is stopping ([20d7d1a](https://github.com/yannelli/pi-rust-extensions/commit/20d7d1a15da94b9f37edea002749c84e7b47308d))

## [0.5.44] - 2026-12-26

### Fixed

- **daemon:** keep an unreadable agent list ([357d506](https://github.com/yannelli/pi-rust-extensions/commit/357d506f103d50fd8d09c9e1a339ea71961fbb09))

## [0.5.43] - 2026-12-26

### Added

- **subagents:** background agents tab ([b14908a](https://github.com/yannelli/pi-rust-extensions/commit/b14908ae9c4fe9885737c6c6596b84d256f7c0b2))
- **daemon:** agents view on the pi command ([9e0bd53](https://github.com/yannelli/pi-rust-extensions/commit/9e0bd530fe2ad0111571e8f11fad989a305b5e64))
- **marketplace:** shell commands in the catalog ([4b0393c](https://github.com/yannelli/pi-rust-extensions/commit/4b0393c464b292c43dc2273a26dde42f484927b7))
- **sdk:** shortcut conditions ([328e2a4](https://github.com/yannelli/pi-rust-extensions/commit/328e2a4f72dc871737702945fe9348213760680c))
- **daemon:** add daemon extension ([8cb38a8](https://github.com/yannelli/pi-rust-extensions/commit/8cb38a889881210c9a74f85908c6276179199d21))

### Fixed

- **subagents:** identify unavailable agent models ([e363f8a](https://github.com/yannelli/pi-rust-extensions/commit/e363f8a561feb19f83f4e3bfbcc7caea03a01a43))
- **subagents:** show individual run directories ([afd039b](https://github.com/yannelli/pi-rust-extensions/commit/afd039b20138d5c547312af268ffda6e4b72be2e))
- **subagents:** preserve resume messages ([044dcab](https://github.com/yannelli/pi-rust-extensions/commit/044dcab744660cf62919ff8b71bd3f99188087dd))
- **daemon:** report runs that start before the events ([a88ac05](https://github.com/yannelli/pi-rust-extensions/commit/a88ac0539d89a0b2dfc4b130d3aa0dc66791c79b))

## [0.5.42] - 2026-12-26

### Fixed

- **subagents:** ignore fleet counter clicks ([4d6d05e](https://github.com/yannelli/pi-rust-extensions/commit/4d6d05ebe40e4cdff5ae391a55bb9bad314b6986))
- **subagents:** sync turn limit metadata ([98a51d3](https://github.com/yannelli/pi-rust-extensions/commit/98a51d359fc1584f14b97d178e62e95faa406155))
- **subagents:** expand panels and clarify limits ([f7bfae7](https://github.com/yannelli/pi-rust-extensions/commit/f7bfae7105afe8c98693630d15f61950382ad412))
- **subagents:** enforce max depth for every child ([7094917](https://github.com/yannelli/pi-rust-extensions/commit/70949170b5f5372e9b7d6ab17502222789886078))
- **subagents:** keep the selection on screen in /agents ([48dfc48](https://github.com/yannelli/pi-rust-extensions/commit/48dfc488943fd05e8456acbbeaf9da4b7a927f02))

## [0.5.41] - 2026-12-25

### Added

- describe the settings and commands of every extension ([a44b014](https://github.com/yannelli/pi-rust-extensions/commit/a44b01489f36d59140b150207a0a96d8ce58cc2a))
- **deferred:** describe settings and write session state ([75be9bf](https://github.com/yannelli/pi-rust-extensions/commit/75be9bffd4413e003b79750014f4fcda03f4b61d))
- **sdk:** describe settings and commands with --describe ([08d0864](https://github.com/yannelli/pi-rust-extensions/commit/08d0864823731d05fdf81dbaf68009021448152b))

## [0.5.40] - 2026-12-25

### Added

- **subagents:** add fleet, workflows, and schedules ([d8fda60](https://github.com/yannelli/pi-rust-extensions/commit/d8fda60b9440808d1db7a23fea9223d1c208ee58))

## [0.5.39] - 2026-12-25

### Fixed

- **statusline:** show the request login usage ([e1dedc9](https://github.com/yannelli/pi-rust-extensions/commit/e1dedc976c428834ea578337f1d0dc178680fa97))

## [0.5.38] - 2026-12-24

### Added

- **todo-tree:** change settings without the panel ([1dbb9ab](https://github.com/yannelli/pi-rust-extensions/commit/1dbb9ab4f65322f3805a842106cf9b4ecfe50a2e))

### Fixed

- **recap:** wrap the widget headline ([9b518c8](https://github.com/yannelli/pi-rust-extensions/commit/9b518c827864d0e331eb3233e4cf9c45b0b7d962))

## [0.5.37] - 2026-12-24

### Fixed

- **lens:** retry a tool that is still open for writing ([3fc5e51](https://github.com/yannelli/pi-rust-extensions/commit/3fc5e512f93e49e71b46b31d3e13f92047a071d0))

## [0.5.36] - 2026-12-24

### Added

- **todo-tree:** add agent guide setting ([2a344ca](https://github.com/yannelli/pi-rust-extensions/commit/2a344ca1c3c1e9800c93bab53ff06834d6e75a7d))

### Fixed

- **recap:** lead recaps with the goal ([4c6677e](https://github.com/yannelli/pi-rust-extensions/commit/4c6677e4788fd3bafdd5ec2add307f9303ff032f))

## [0.5.35] - 2026-12-24

### Changed

- **observational-memory:** check turns against the remaining headroom ([883badc](https://github.com/yannelli/pi-rust-extensions/commit/883badc90665daca64b3ba9d41a4a993fe719f66))
- **iterm2:** subscribe only inside iTerm2 ([4e74a93](https://github.com/yannelli/pi-rust-extensions/commit/4e74a934ba19d5a8fa0f43b7067d9b30c4387d8b))
- **statusline:** skip render events outside the TUI ([adecd93](https://github.com/yannelli/pi-rust-extensions/commit/adecd93f67af5c3b105c4efc8359afc6cd3f425d))
- **hooks:** subscribe once a hook exists ([dac38c6](https://github.com/yannelli/pi-rust-extensions/commit/dac38c69a3aeadb43ad54dc37887e088687b9c8a))
- **sdk:** direct stdio and deferred event subscriptions ([da9c91d](https://github.com/yannelli/pi-rust-extensions/commit/da9c91d42a52a966ed3e15a86f89f0fcfd870899))
- **tool-results:** stream terminal cleanup ([1de1756](https://github.com/yannelli/pi-rust-extensions/commit/1de175622db746a7952e9ec7b98634fcdb5bd389))
- **todo:** reuse committed task snapshots ([03a1229](https://github.com/yannelli/pi-rust-extensions/commit/03a1229da3b989a62f81fb59cf50dc2fde84a36a))
- **sdk:** serialize protocol messages directly ([9b1791a](https://github.com/yannelli/pi-rust-extensions/commit/9b1791a125a1f7c06a5883506bd5ae096dc7d43b))

## [0.5.34] - 2026-12-24

### Added

- **release:** version changed extensions ([cd3a782](https://github.com/yannelli/pi-rust-extensions/commit/cd3a782c335cb636e1a482ddb4d6825c077547f1))
- **marketplace:** split extension binaries ([22e026f](https://github.com/yannelli/pi-rust-extensions/commit/22e026f3d73a02d902f60c6708159933ef47baa3))
- **statusline:** show live model settings ([3ddf692](https://github.com/yannelli/pi-rust-extensions/commit/3ddf692f4393d1074043d6a2a38d3ce05e9923bc))

### Changed

- **extensions:** trim release dependencies ([de19485](https://github.com/yannelli/pi-rust-extensions/commit/de19485647f8b2da8f173cf5ba972d05947a1f16))

## [0.5.33] - 2026-12-23

### Fixed

- **recap:** keep complete preview sentences ([83ae78d](https://github.com/yannelli/pi-rust-extensions/commit/83ae78dc310058d78359b42356ccdfc8fb77fc1a))
- **recap:** wait for quiet sessions ([4bd490a](https://github.com/yannelli/pi-rust-extensions/commit/4bd490a824918544b409166c64ee237916537c48))
- **recap:** shorten recap previews ([ea95947](https://github.com/yannelli/pi-rust-extensions/commit/ea9594782291b87d8767daa647e47f5abde56aa3))

## [0.5.32] - 2026-12-23

### Added

- **todo-tree:** share nested tasks and notes across scoped agents (#91) ([0c2e0d5](https://github.com/yannelli/pi-rust-extensions/commit/0c2e0d5c489c2db5b3a26f522ed38d0d4fc5f6b8))

## [0.5.31] - 2026-12-23

### Added

- **recap:** add recaps that keep the latest state of the work in view ([574929f](https://github.com/yannelli/pi-rust-extensions/commit/574929f28e98ab9d81c84dc146eb81b1414f7e6c))

## [0.5.30] - 2026-12-22

### Fixed

- **background-tasks:** confirm receipts on older pi hosts ([d94ee9a](https://github.com/yannelli/pi-rust-extensions/commit/d94ee9a434cf63eb3e062a7c5db4fbb0ef535291))
- **background-tasks:** confirm saved notices by ID ([7c75822](https://github.com/yannelli/pi-rust-extensions/commit/7c758225bf9ecfb6493c9bcdfa7293d6be3b8070))

## [0.5.29] - 2026-12-20

### Added

- **subagents,workflows:** accept the thinking modes as explicit levels ([f67dbb0](https://github.com/yannelli/pi-rust-extensions/commit/f67dbb013a4bbbf2dbcb24437f768a1548531ef4))
- **subagents,workflows:** children inherit the effort of a thinking mode ([6a87850](https://github.com/yannelli/pi-rust-extensions/commit/6a87850efedcebf973e24af480a3531aba384505))

## [0.5.28] - 2026-11-25

### Added

- ssh bash routing tools, Windows ssh, and a port for launch_browser (#84) ([65ef865](https://github.com/yannelli/pi-rust-extensions/commit/65ef865b3b0f461351d2d1b892655b49697e5fd2))
- **subagents:** load agents from the folders other pi subagent extensions use ([e0dd9b2](https://github.com/yannelli/pi-rust-extensions/commit/e0dd9b270cbc45112cc62e4dc978045232767fe8))

## [0.5.27] - 2026-11-25

### Fixed

- **plan-mode:** point the hidden tool advice at deferred rules ([ec92e30](https://github.com/yannelli/pi-rust-extensions/commit/ec92e30f6dc5dca050f56020c3da7eb73b2ca0dd))
- **deferred:** keep plan mode tools on by default ([36ea73e](https://github.com/yannelli/pi-rust-extensions/commit/36ea73e6685c573a41f506bc646104a296d193b6))

## [0.5.26] - 2026-11-25

### Added

- **plan-mode:** keep the plan tools visible and warn about tools the agent cannot use ([52d52bb](https://github.com/yannelli/pi-rust-extensions/commit/52d52bb668fabfc7e14d7ad8679feb5f5d7f976e))
- **plan-mode:** add codex-like /plan mode ported from @narumitw/pi-plan-mode ([d8fe1dc](https://github.com/yannelli/pi-rust-extensions/commit/d8fe1dc730b20b33ea0837b4780b40bee4dc75d0))

### Fixed

- **plan-mode:** check tools at call time and limit only typed answers ([b64eaef](https://github.com/yannelli/pi-rust-extensions/commit/b64eaef0438fe8a10b17647f4d91bfd6a78de057))

## [0.5.25] - 2026-11-24

### Fixed

- **subscription-router:** remove temp files that killed writers left ([884c5f0](https://github.com/yannelli/pi-rust-extensions/commit/884c5f04b4356b795a493301ab8533a3ee18a87b))
- **workflows:** make runs reliable and rebuild the /workflows panel ([de3cb47](https://github.com/yannelli/pi-rust-extensions/commit/de3cb47283130a0b91fcfe7dc6b0b17c76cfaaf1))

## [0.5.24] - 2026-11-23

### Added

- **iterm2:** add /iterm2 panel with tab color themes and per-state colors (#79) ([56ae981](https://github.com/yannelli/pi-rust-extensions/commit/56ae981d4bc8f6ea2cb164a0fc9a0dd79f2be7f8))

## [0.5.23] - 2026-11-22

### Fixed

- **hooks:** show conflict tags only under warn and override ([7be1016](https://github.com/yannelli/pi-rust-extensions/commit/7be1016cfdc9eab2e8adeed251ca5f9fecbb77cf))

## [0.5.22] - 2026-11-22

### Fixed

- **web-search:** send Claude Code 2.1.322 on Anthropic OAuth searches ([25e93c3](https://github.com/yannelli/pi-rust-extensions/commit/25e93c3f5d89835cd24299cd35ab56c16091de73))

## [0.5.21] - 2026-11-21

### Added

- **hooks:** load Codex plugin, MDM, cloud cache, and managed_config.toml hooks ([7737076](https://github.com/yannelli/pi-rust-extensions/commit/7737076574eb9577107c08d46e2a98bf6304ac12))
- **hooks:** read Claude managed policy from MDM, the registry, and the server-managed cache ([f6ba44a](https://github.com/yannelli/pi-rust-extensions/commit/f6ba44a2bbaf9d6c4633bd13feda7537f555403e))
- **hooks:** add Claude Code's prompt and agent hook limit behind a switch ([20e1f5e](https://github.com/yannelli/pi-rust-extensions/commit/20e1f5e07510288524fcaaa07f31898cab94d395))
- **hooks:** support Codex onFailure behind the codex/onFailure switch ([e8ccba4](https://github.com/yannelli/pi-rust-extensions/commit/e8ccba4785e0f0a1ce4233a31a8cc5fa1ccc95ee))
- **hooks:** send PreCompact stdout as compaction instructions ([648c5db](https://github.com/yannelli/pi-rust-extensions/commit/648c5db268077a175ae6c53ed080c4baab66c75c))
- **hooks:** run force-enabled plugin hooks under managed hook gates ([0e96f4b](https://github.com/yannelli/pi-rust-extensions/commit/0e96f4b38ab397bd302b4daade489dbb762114d5))
- **hooks:** add feature switches to the /hooks Settings tab ([a374b89](https://github.com/yannelli/pi-rust-extensions/commit/a374b89f8ee4d10b244e147b18b4bbdd36784c73))
- **hooks:** merge hooks by layer, load managed hooks, and match the Nov 2026 docs ([2950246](https://github.com/yannelli/pi-rust-extensions/commit/29502460bf9fd8a3f458c3e8eebb639a6fe3c360))

### Fixed

- **hooks:** keep admin locks when the server copy picks first-wins ([9ea7350](https://github.com/yannelli/pi-rust-extensions/commit/9ea735043612766d77cc3d5cd23d98cba8fbc33c))
- **hooks:** turn off all Codex hooks when a root source sets hooks = false ([66a7021](https://github.com/yannelli/pi-rust-extensions/commit/66a7021c93a3ccb5e63b5d178aeac4d7b0a63a95))
- **hooks:** fix review findings in the stacked hooks changes ([c946afd](https://github.com/yannelli/pi-rust-extensions/commit/c946afdb36a06dee4f8f7a3736ab021b44f53ba8))
- **hooks:** gate PreCompact instructions on the compactionInstructions host feature ([181f36c](https://github.com/yannelli/pi-rust-extensions/commit/181f36c66327aaf542ec8109e22733209cb97e60))
- **hooks:** apply stricter cloud requirements and keep plugin hooks disabled ([75c42c5](https://github.com/yannelli/pi-rust-extensions/commit/75c42c5062cd6a632f6080bb7270125e13c9a3e7))
- **hooks:** ask for trust on user-writable managed hooks and limit plutil and reg ([dff2958](https://github.com/yannelli/pi-rust-extensions/commit/dff2958eec22fa6f614b6c419732258f0ae3423d))
- **hooks:** load the Codex cloud cache as user hooks and recheck plugin files ([3fd64af](https://github.com/yannelli/pi-rust-extensions/commit/3fd64afc72cb88ee6b71eb9182e6ecc562691983))
- **hooks:** say when the signature file moves and that pi skips the hook approval ([f745487](https://github.com/yannelli/pi-rust-extensions/commit/f74548742bb001bc8221e74f6bfc27644b1eb53d))
- **hooks:** match Claude Code on the server cache age, merged disableAllHooks, and the plist user ([8f46a72](https://github.com/yannelli/pi-rust-extensions/commit/8f46a7274d67962bc1e4bab55723d0db7a994db4))
- **hooks:** run Codex mcp_tool and asyncRewake hooks in the foreground ([41747ae](https://github.com/yannelli/pi-rust-extensions/commit/41747ae0dbd6f660f4f85a631250c438b6f4c83d))
- **hooks:** fail Codex hookSpecificOutput without a valid hookEventName ([d00d7d5](https://github.com/yannelli/pi-rust-extensions/commit/d00d7d55d2e15ce03fb348b25dbbada5497fa2ff))
- **hooks:** match Codex inline hook shapes and skip Codex-only plugin hooks ([2aa3257](https://github.com/yannelli/pi-rust-extensions/commit/2aa325740de89cad4dc5d829510a66df023ec750))
- **hooks:** apply managed HTTP allowlists with the Claude source off ([27ca1ab](https://github.com/yannelli/pi-rust-extensions/commit/27ca1ab0985a9876fdfb8a3271b104082f43f750))
- **hooks:** keep async prompt and agent hooks out of the hook limit ([1a7e5c7](https://github.com/yannelli/pi-rust-extensions/commit/1a7e5c72b9494e7b604c4e4d8492b6cd9c0f9b1a))
- **hooks:** apply Claude managed plugin gates with the Claude source off ([cd18694](https://github.com/yannelli/pi-rust-extensions/commit/cd18694bea4f4cf9d6c2f4db8ebb47389a1c7dae))
- **hooks:** correct the force-enabled plugin switch text and limits ([7612fdf](https://github.com/yannelli/pi-rust-extensions/commit/7612fdf568add2b9952adbf7ddb495dab6776ad2))

## [0.5.20] - 2026-11-19

### Fixed

- **hooks:** run shell-form hooks with Git Bash on Windows ([0c5650d](https://github.com/yannelli/pi-rust-extensions/commit/0c5650dba98caec7771529f70ed37ab538264d2b))

## [0.5.19] - 2026-11-19

### Added

- **background-tasks:** tasks survive pi restarts in RPC mode and re-attach ([a1b9edc](https://github.com/yannelli/pi-rust-extensions/commit/a1b9edc3bdd6ebf173223d56849cf9f14b1776fe))

### Changed

- **sdk:** ask pi for the boundary context only when a handler reads it ([00212f8](https://github.com/yannelli/pi-rust-extensions/commit/00212f8f4c103bdf50aa2452983f5739f1985e91))

## [0.5.18] - 2026-11-19

### Added

- **subagents:** background runs survive pi restarts and re-attach ([cde8602](https://github.com/yannelli/pi-rust-extensions/commit/cde8602466a0f07e3d258f98e8529090cc4c9861))

## [0.5.17] - 2026-11-19

### Fixed

- **goal:** add the pi-goal-x details to goal tool results ([8755593](https://github.com/yannelli/pi-rust-extensions/commit/87555934d653ad19494403b9b61e260065346524))
- **todo:** report update as the details action of added actions ([b633bb7](https://github.com/yannelli/pi-rust-extensions/commit/b633bb7f7f41190ecbb45546755c4d9cf5029db3))
- **subagents:** match the Paseo subagent contracts ([7e5d787](https://github.com/yannelli/pi-rust-extensions/commit/7e5d787acf25ee05ed85bf30a616b9ad70521ff8))

## [0.5.16] - 2026-11-18

### Added

- **subscription-router:** /router menu, model access per account, indicator settings ([5c34b2c](https://github.com/yannelli/pi-rust-extensions/commit/5c34b2c172b0a8f672206c7e9f21f0d0dda78069))

## [0.5.15] - 2026-11-11

### Added

- **hybrid-router:** route prompts between a local and a remote model with /hybrid ([0812b3d](https://github.com/yannelli/pi-rust-extensions/commit/0812b3d90ae829bb54bb09c294cbf9b31f0af6b4))
- **claude-marketplace:** a /claude-plugins panel like /deferred's ([589d313](https://github.com/yannelli/pi-rust-extensions/commit/589d313f17ef0acbb0a1dc8c5ee4939f262d3e3e))
- **subscription-router:** manage accounts without dialogs ([8be954f](https://github.com/yannelli/pi-rust-extensions/commit/8be954fb7c09f3cb7b1ad246cbaa407cf454e5c2))
- **subscription-router:** accounts behind one provider, picked per request ([2a44409](https://github.com/yannelli/pi-rust-extensions/commit/2a44409e999359e91ffe777752f59626d81c4cc5))

## [0.5.14] - 2026-11-04

### Added

- read project config from the main checkout in git worktrees ([727fb55](https://github.com/yannelli/pi-rust-extensions/commit/727fb550409561914466a11f90ea4f9714a72591))
- **typesafe:** review and block tool calls against custom rules ([401d176](https://github.com/yannelli/pi-rust-extensions/commit/401d176de2ad174a35ad9957021e9f00e09989c3))

## [0.5.13] - 2026-11-04

### Added

- **workflows:** live agent output in the run view and steering with m ([bcb7cf8](https://github.com/yannelli/pi-rust-extensions/commit/bcb7cf840bdf21fb9df32220948651ce1e10a9ed))

## [0.5.12] - 2026-11-04

### Added

- **subagents:** rework the /agents panel ([10be225](https://github.com/yannelli/pi-rust-extensions/commit/10be2254c89cbb8605f685dc0dfa3ace74824a1a))
- **claude-marketplace:** install LSP servers of Claude plugins into lens ([76e6fae](https://github.com/yannelli/pi-rust-extensions/commit/76e6faea4e0ad564bbf0b2b1262f53fd51bdcb99))
- **lens:** run LSP servers for any file extension from server files ([f3ba3eb](https://github.com/yannelli/pi-rust-extensions/commit/f3ba3eb1243f23158f44f0888eb3c2a4e175924b))

## [0.5.11] - 2026-11-04

### Added

- **workflows:** background runs and approvals that wait for the user ([2e6257b](https://github.com/yannelli/pi-rust-extensions/commit/2e6257b2011b402caed3df5b2f97ff0c525071f8))

## [0.5.10] - 2026-11-04

### Added

- register the timers and simple-goal extensions ([d2036ba](https://github.com/yannelli/pi-rust-extensions/commit/d2036ba6daa1a9a8abe37d824692e85933cb9783))
- **typesafe:** list OpenRouter decision models with context and pricing ([0315342](https://github.com/yannelli/pi-rust-extensions/commit/0315342c31abe6d0c857d57ce9b4bbc4babd7712))
- **simple-goal:** add a single objective judged by TypeSafe or an LLM evaluator ([0370577](https://github.com/yannelli/pi-rust-extensions/commit/037057754cf10891adb3fad4e10d7176ad46bce5))
- **timers:** add sleep, heartbeat, and schedule tools ([493de34](https://github.com/yannelli/pi-rust-extensions/commit/493de3425dd93dccabb4150f1ee196fa287a2f88))
- **subagents:** add agent_message between agents and retry result delivery ([9167f15](https://github.com/yannelli/pi-rust-extensions/commit/9167f155d8ebd7e3236671ae272816f2a0b5fb42))
- **background-tasks:** emit agent:wake after a notification that starts a turn ([e1fb959](https://github.com/yannelli/pi-rust-extensions/commit/e1fb95967ac0e6560b2909e99c70eceb14cda3f9))
- **workflows:** fixed and dynamic multi-agent workflows ([ada1046](https://github.com/yannelli/pi-rust-extensions/commit/ada10461b5b249f27e64a68ceab640ca64150429))
- **subagents:** offer agent configs as deferrable context entries ([d8c83a9](https://github.com/yannelli/pi-rust-extensions/commit/d8c83a982f998575607921dcdcb926cc5452151b))
- **tool-results:** durable result store and expandable full results ([34b6bb2](https://github.com/yannelli/pi-rust-extensions/commit/34b6bb2faae35ff037f0ad09b0af96acf3a622ec))
- **claude-marketplace:** config overrides, plugin env, model rules, and skill sources ([c155321](https://github.com/yannelli/pi-rust-extensions/commit/c155321cade0dda47cef8c729a2ddaddb6a96705))
- **compact-tui:** border color, prompt layouts, and list overflow ([c3c07ff](https://github.com/yannelli/pi-rust-extensions/commit/c3c07ffefe9497b0accc98cd46c1dfce0ac08f0a))
- **tool-results:** add an extension that shrinks tool results ([fb3f6b0](https://github.com/yannelli/pi-rust-extensions/commit/fb3f6b08ed469f446790978adec859dde1236486))
- **claude-marketplace:** install output styles, bin, and user config of Claude plugins ([e86e6ba](https://github.com/yannelli/pi-rust-extensions/commit/e86e6ba1b6672e8a118bc81e1fc532d5922d7c58))

### Changed

- cut the prompt size of subagent, recall, web, marketplace, deferred and chrome tools ([59160da](https://github.com/yannelli/pi-rust-extensions/commit/59160daf03acef783395c68903452a0b6898ca60))
- cut the prompt size of todo, ask_user_question, background and goal tools ([7aaf2fa](https://github.com/yannelli/pi-rust-extensions/commit/7aaf2fa8ae8925b68eecafdec5bd412f2698dcdf))

### Fixed

- **subagents:** leave the agent file path out of context entries ([a7164c2](https://github.com/yannelli/pi-rust-extensions/commit/a7164c2096ce831143efd261e55a35b223b6b775))
- **subscription-router:** declare cached slot providers at initialize ([6116876](https://github.com/yannelli/pi-rust-extensions/commit/611687672f42012a2cbbe03c58daaa2e3acb8a73))
- **subagents:** report results in the shape Paseo's pi-subagents adapter reads ([3e8bd74](https://github.com/yannelli/pi-rust-extensions/commit/3e8bd743be0fd1bc7cb4e1aa44c01521a9085496))

## [0.5.9] - 2026-11-03

### Added

- **deferred:** user-only skills, repo-scoped rules, and MCP off ([c8d1cbe](https://github.com/yannelli/pi-rust-extensions/commit/c8d1cbedd0210230a0253518b2c704714f921cde))
- **statusline:** shade contextBar cells by part of the context ([e87dad4](https://github.com/yannelli/pi-rust-extensions/commit/e87dad4aff84af5c2d6006789127595a009039b6))

## [0.5.8] - 2026-11-03

### Added

- **statusline:** draw contextBar as 10 braille cells in 5% steps ([05e1aff](https://github.com/yannelli/pi-rust-extensions/commit/05e1affca76774fc1976b16c2a1af0c4611d7651))

## [0.5.7] - 2026-11-02

### Added

- **statusline:** draw contextBar with braille cells ([f069e57](https://github.com/yannelli/pi-rust-extensions/commit/f069e57b726e555e1c7591eb9807e0eed8dd235a))

## [0.5.6] - 2026-11-02

### Added

- **hooks:** run mcp_tool and agent hook handlers ([0cf443c](https://github.com/yannelli/pi-rust-extensions/commit/0cf443c1cf72ba82e767400d1df546c76ae69fe7))

## [0.5.5] - 2026-11-02

### Added

- **compact-tui:** add a compact, animated TUI extension ([07f1a74](https://github.com/yannelli/pi-rust-extensions/commit/07f1a741c41fd948d1804022d33da1e957e2da74))
- **sdk:** tool renderers for other tools, row spinners and refresh, theme, working indicator, and chat style ([f6a8a9b](https://github.com/yannelli/pi-rust-extensions/commit/f6a8a9bc02a70ed31683f2f64977a8929b27e312))
- **hooks:** match Claude hook regexes with JavaScript syntax ([f6ad551](https://github.com/yannelli/pi-rust-extensions/commit/f6ad551dc9376a846c41284e0e85516c2f91b8c0))

### Fixed

- **statusline:** use the colors of pi's theme and follow footer changes ([bd23d6c](https://github.com/yannelli/pi-rust-extensions/commit/bd23d6c5f23a9741df73745e37454a28447399e0))

## [0.5.4] - 2026-11-02

### Added

- **hooks:** send the missing Claude input fields and honor sessionTitle and interrupt ([d6e106c](https://github.com/yannelli/pi-rust-extensions/commit/d6e106c126286820a8e761a1068e069cbafdd4a6))

## [0.5.3] - 2026-11-02

### Added

- **hooks:** fire the remaining Claude hook events ([83f4208](https://github.com/yannelli/pi-rust-extensions/commit/83f4208ed797efb03130677e3bd17f54a2f098a8))

## [0.5.2] - 2026-11-02

### Fixed

- **hooks:** match the current Claude and Codex hooks docs ([f1fec65](https://github.com/yannelli/pi-rust-extensions/commit/f1fec658690d23df9ff45a5766029f5e1238e3d3))

## [0.5.1] - 2026-11-02

### Added

- **deferred:** add an /acp-style /deferred panel ([9f85ed6](https://github.com/yannelli/pi-rust-extensions/commit/9f85ed6d26a0f15a7433ce21c107be0e2831c118))
