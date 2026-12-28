# Sourced by the scripts that run in Fedora: the repository and where cargo builds. PDFAPP_TARGET
# moves the builds out of the repository, as the container does.
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
root_target=${PDFAPP_TARGET:+$PDFAPP_TARGET/root}
root_target=${root_target:-$root/target}
linux_target=${PDFAPP_TARGET:+$PDFAPP_TARGET/linux}
linux_target=${linux_target:-$root/linux/target}
export PDFAPP_SHOTS=${PDFAPP_SHOTS:-$root/linux/shots}
