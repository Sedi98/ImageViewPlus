# built from the finished program: nothing is compiled, stripped or split off here
%global debug_package %{nil}
%global __strip /bin/true
%global _build_id_links none

Name:     imageviewplus
Version:  @VERSION@
Release:  1
Summary:  Image viewer and editor
License:  MIT
URL:      https://github.com/Sedi98/ImageViewPlus
# loaded while running, so not found from the program
Requires: libwayland-client.so.0()(64bit)
Requires: libwayland-egl.so.1()(64bit)
Requires: libEGL.so.1()(64bit)
Requires: libvulkan.so.1()(64bit)
Recommends: mesa-vulkan-drivers
Recommends: xdg-desktop-portal
Suggests: cups-client

%description
Views BMP, GIF, JPEG, PNG and APNG, WebP, JPEG XL, SVG, Radiance HDR and OpenEXR pictures,
edits them and prints them.

%install
mkdir -p %{buildroot}
cp -a %{tree}/. %{buildroot}/

%files
/usr/bin/imageviewplus
/usr/share/applications/imageviewplus.desktop
/usr/share/icons/hicolor/*/apps/imageviewplus.*
/usr/share/metainfo/@ID@.metainfo.xml
/usr/share/doc/imageviewplus
