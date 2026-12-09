{
  description = "raiseattention: where haven't you caught your exceptions?";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
    pyproject-nix = {
      url = "github:pyproject-nix/pyproject.nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    pyproject-build-systems = {
      url = "github:pyproject-nix/build-system-pkgs";
      inputs = {
        pyproject-nix.follows = "pyproject-nix";
        nixpkgs.follows = "nixpkgs";
      };
    };
    uv2nix = {
      url = "github:pyproject-nix/uv2nix";
      inputs = {
        pyproject-nix.follows = "pyproject-nix";
        nixpkgs.follows = "nixpkgs";
      };
    };
  };

  outputs = { self, nixpkgs, pyproject-nix, pyproject-build-systems, uv2nix }:
    let
      inherit (nixpkgs) lib;
      systems = lib.systems.flakeExposed;
      forAllSystems = lib.genAttrs systems;
      
      # Load workspace from uv.lock
      workspace = uv2nix.lib.workspace.loadWorkspace { workspaceRoot = ./.; };

      # what the python environments hold. the root project is left out of them,
      # since it's the rust checker and builds with cargo
      pythonDeps = {
        standardstubber = [ ];
        pytest = [ ];
        ruff = [ ];
        mypy = [ ];
        basedpyright = [ ];
        meadoc = [ ];
      };

    in {
      packages = forAllSystems (system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          python = pkgs.python312;
          
          # Base package set from pyproject.nix
          baseSet = pkgs.callPackage pyproject-nix.build.packages { inherit python; };
          
          # Workspace overlay from uv.lock
          workspaceOverlay = workspace.mkPyprojectOverlay { sourcePreference = "wheel"; };
          
          # Combine overlays: build-systems first, then workspace
          # Order matters! Build systems must be available for workspace packages
          pythonSet = baseSet.overrideScope (lib.composeManyExtensions [
            pyproject-build-systems.overlays.default
            workspaceOverlay
          ]);
          
          # the checker is rust. the python that's left is the miner
          raiseattention = pkgs.rustPlatform.buildRustPackage {
            pname = "raiseattention";
            version = "2026.12.9-beta.3";
            src = lib.fileset.toSource {
              root = ./.;
              fileset = lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./crates ];
            };
            cargoLock.lockFile = ./Cargo.lock;
            meta.mainProgram = "raiseattention";
          };

        in {
          inherit raiseattention;
          default = raiseattention;
        });

      devShells = forAllSystems (system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          python = pkgs.python312;
          
          baseSet = pkgs.callPackage pyproject-nix.build.packages { inherit python; };
          workspaceOverlay = workspace.mkPyprojectOverlay { sourcePreference = "wheel"; };
          
          pythonSet = baseSet.overrideScope (lib.composeManyExtensions [
            pyproject-build-systems.overlays.default
            workspaceOverlay
          ]);
          
          venv = pythonSet.mkVirtualEnv "raiseattention-dev-env" pythonDeps;
          
        in {
          default = pkgs.mkShell {
            name = "raiseattention-dev";
            packages = [
              venv pkgs.uv pkgs.ruff pkgs.mypy pkgs.basedpyright
              pkgs.cargo pkgs.rustc pkgs.clippy pkgs.rustfmt pkgs.maturin
            ];
            env = {
              UV_PYTHON_DOWNLOADS = "never";
              UV_PYTHON = "${venv}/bin/python";
            };
            shellHook = ''
              echo "raiseattention dev shell"
              echo "python: $(python --version)"
              echo ""
              echo "run all tests:"
              echo "  cargo test"
              echo "  uv run pytest src/standardstubber/tests -v"
            '';
          };
        });

      checks = forAllSystems (system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          python = pkgs.python312;
          
          baseSet = pkgs.callPackage pyproject-nix.build.packages { inherit python; };
          workspaceOverlay = workspace.mkPyprojectOverlay { sourcePreference = "wheel"; };
          
          pythonSet = baseSet.overrideScope (lib.composeManyExtensions [
            pyproject-build-systems.overlays.default
            workspaceOverlay
          ]);
          
          venv = pythonSet.mkVirtualEnv "raiseattention-check-env" pythonDeps;
          
        in {
          # unit tests only - integration tests require external tools that don't
          # work well in the sandboxed nix build environment (different behavior)
          unit-tests = pkgs.runCommand "unit-tests" { nativeBuildInputs = [ venv ]; } ''
            export HOME=$(mktemp -d)
            export XDG_CACHE_HOME=$HOME/.cache
            cp -r ${./.} $HOME/project
            cd $HOME/project
            ${venv}/bin/python -m pytest src/standardstubber/tests -v --tb=short
            touch $out
          '';
          });

      apps = forAllSystems (system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          python = pkgs.python312;

          baseSet = pkgs.callPackage pyproject-nix.build.packages { inherit python; };
          workspaceOverlay = workspace.mkPyprojectOverlay { sourcePreference = "wheel"; };

          pythonSet = baseSet.overrideScope (lib.composeManyExtensions [
            pyproject-build-systems.overlays.default
            workspaceOverlay
          ]);

          venv = pythonSet.mkVirtualEnv "raiseattention-app-env" pythonDeps;

           unit-tests-script = pkgs.writeShellScriptBin "unit-tests" ''
              export HOME=$(mktemp -d)
              export XDG_CACHE_HOME=$HOME/.cache
              cp -r ${./.} $HOME/project
              cd $HOME/project
              ${venv}/bin/python -m pytest src/standardstubber/tests -v --tb=short
            '';

           lint-script = pkgs.writeShellScriptBin "lint" ''
             export HOME=$(mktemp -d)
             cp -r ${./.} $HOME/project
             cd $HOME/project
             echo "running ruff check..."
             ${venv}/bin/python -m ruff check src
             echo "running ruff format check..."
             ${venv}/bin/python -m ruff format --check src
             echo "running basedpyright..."
             ${venv}/bin/python -m basedpyright src/standardstubber/standardstubber
             echo "running mypy..."
             ${venv}/bin/python -m mypy src/standardstubber/standardstubber
             echo "lint complete"
           '';

        in {
          unit-tests = {
            type = "app";
            program = "${unit-tests-script}/bin/unit-tests";
          };
          lint = {
            type = "app";
            program = "${lint-script}/bin/lint";
          };
        });
    };
}
