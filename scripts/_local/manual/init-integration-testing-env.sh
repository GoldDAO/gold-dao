# Has to be a version the pocket-ic crate in Cargo.lock accepts (12.0.0 up to, not including, 13).
# The tests only use this binary when POCKET_IC_BIN points to it, otherwise the crate downloads its own.
POCKET_IC_SERVER_VERSION="12.0.0"

if [[ $OSTYPE == "linux-gnu"* ]]
then
    PLATFORM=linux
elif [[ $OSTYPE == "darwin"* ]]
then
    PLATFORM=darwin
else
    echo "OS not supported: ${OSTYPE:-$RUNNER_OS}"
    exit 1
fi

# Apple Silicon gets the arm64 build instead of the x86_64 one under Rosetta. Ask sysctl,
# because uname -m says x86_64 when the shell itself runs under Rosetta.
if [[ $PLATFORM == darwin ]] && [[ $(sysctl -n hw.optional.arm64 2>/dev/null) == 1 ]]
then
    ARCH=arm64
else
    case $(uname -m) in
        x86_64) ARCH=x86_64 ;;
        arm64|aarch64) ARCH=arm64 ;;
        *) echo "Architecture not supported: $(uname -m)"; exit 1 ;;
    esac
fi

cd backend/integration_testing
echo "PocketIC ${POCKET_IC_SERVER_VERSION} (${ARCH}-${PLATFORM}) download starting"
curl -fLsS https://github.com/dfinity/pocketic/releases/download/${POCKET_IC_SERVER_VERSION}/pocket-ic-${ARCH}-${PLATFORM}.gz -o pocket-ic.gz || exit 1
gzip -df pocket-ic.gz
chmod +x pocket-ic

if [[ "$OSTYPE" == "darwin"* ]]; then
    xattr -dr com.apple.quarantine pocket-ic
fi

echo "PocketIC download completed"
cd ../..
